# many-ai-cli

![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey)
![License](https://img.shields.io/badge/license-MIT-green)
![Rust](https://img.shields.io/badge/rust-1.100.1-blue)

https://github.com/user-attachments/assets/5b330094-9609-40ec-b059-c3dae964684f

*20-second overview · Japanese text · Music · Recreated demo screens.*

<details>
<summary>Video credits</summary>

Music: [Happy Beats & Business Moves Vol. 1](https://ende.app/en/song/12866-happy-beats-business-moves-vol-1) by Sascha Ende, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Edited to 20 seconds with volume adjustments, fades, and added sound effects. Sound effects: Kenney, CC0. Created with [brag](https://github.com/latent-spaces/brag) and Hyperframes.

</details>

<details>
<summary>Watch the approval workflow demo</summary>

![many-ai-cli demo: a conductor AI asks to spawn two child AI sessions, you approve, one child pauses with a question, you answer with one click, and both report done](https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/assets/demo-approval.gif)

</details>

**Seven AI coding CLIs in one dashboard — and extra paid plans where the CLI lets you stack them.** Run `Claude Code`, `Codex CLI`, `GitHub Copilot CLI`, `Cursor Agent CLI`, `Grok Build CLI`, `opencode`, and `Command Code` in parallel; `many-ai-cli` watches every session in a PTY and tells you the moment one of them stops — an approval, a finished task, or an error — even from your phone. Remaining quota for the plans you stacked sits in the same Settings → Usage view.

[日本語版 README はこちら](README.ja.md) · [README tiếng Việt](README.vi.md)

---

## Overview

When you run several AI coding CLIs in parallel across multiple terminals, it's easy to lose track of which session has stopped — so you end up checking the terminals over and over. `many-ai-cli` wraps each CLI in a PTY and notifies your desktop or phone the moment it detects an approval prompt, a finished task, or an error. It also lets you handle approvals and monitor progress from a single browser-based Hub UI. The CLI itself works exactly as before; `many-ai-cli` only adds notifications and an approval GUI on top.

> **Updating from v0.9.0?** v0.10.0 replaces the program inside the release: the executables are now built from Rust (`rust/`) instead of Go. The command names, the settings file (`~/.many-ai-cli/config.yaml`) and the data folder (`~/.many-ai-cli/`) are unchanged. See [Upgrading to 0.10 (Rust)](#upgrading-to-010-rust).

**This role survives the shift toward automatic approvals.** As permission models like Claude Code's auto mode — which only stops for irreversible or destructive actions — become the norm, approval prompts get rarer. They do not disappear: sessions run silently for much longer and then stop just once. When you are running several in parallel, that occasional stop is the easier one to miss. Approval models also differ per CLI and are not being automated in lockstep, so running multiple vendors side by side still needs one place that collects their state. `many-ai-cli` is not a tool for pressing approval buttons on your behalf; it is a tool for **detecting that something has stopped and telling you**.

```
Terminal pane #1              Terminal pane #2
┌────────────────────┐        ┌────────────────────┐
│ many-ai-cli claude  │        │ many-ai-cli codex   │
│  (PTY passthrough) │        │  (PTY passthrough) │
└────────┬───────────┘        └────────┬───────────┘
         │ WebSocket                   │ WebSocket
         └─────────────┬───────────────┘
                       ▼
            ┌──────────────────┐
            │ many-ai-cli serve │  http://127.0.0.1:47777
            │  (Hub daemon)    │
            └────────┬─────────┘
                     │
                     ▼
            ┌──────────────────┐
            │  Browser Hub UI  │
            │  approval popover│
            │  session list    │
            └──────────────────┘
```

Each pane can run any supported provider — `claude`, `codex`, `copilot`, `cursor-agent`, `grok`, `opencode`, or `command-code`; two are shown for illustration.

---

## Supported providers

`many-ai-cli` wraps these AI coding CLIs in a PTY (install the ones you use separately):

| Provider | Subcommand | Notes |
|---|---|---|
| Claude Code | `claude` | Anthropic |
| Codex CLI | `codex` | OpenAI |
| GitHub Copilot CLI | `copilot` | official CLI; OAuth tokens / PATs / credentials are never read, stored, or proxied |
| Cursor Agent CLI | `cursor-agent` | official CLI; sign in first |
| Grok Build CLI | `grok` | xAI's official terminal coding agent; sign in first (requires a **SuperGrok** or **X Premium+** subscription — base X Premium does not include it) |
| opencode | `opencode` | community CLI; sign in first. Instead of pattern-scraping approval prompts, the Hub writes `opencode.json` (`permission: ask` for interactive sessions, `permission: allow` for orchestration children) into the session cwd and restores the original file on session end |
| Command Code | `command-code` | **terminal, spawn, approval cards and the Chat tab are implemented; the end-to-end flow has not been confirmed in a live session yet.** The session runs, the approval-mode select maps onto its own flags, the approval detector's trigger phrases come from a capture of the real permission screens (Command Code 1.53.0), and the Chat tab is read from Command Code's own session file. None of that has been watched working on a running Hub, so answer approvals in the terminal if the action bar does not pick them up. Multiple subscriptions are not supported. The OS aliases `cmd` / `cmdc` are not used as the subcommand, because `cmd` collides with the Windows shell |

**Ollama** is not a separate wrapper. Run Ollama models *through* the `claude` or `codex` wrapper — pick **Ollama Cloud / Ollama Local** in the spawn form's model picker, and the Hub points the Anthropic/OpenAI-compatible endpoint at Ollama (see "Model picker with Ollama routing" in Features).

Gemini CLI is intentionally out of scope.

Want to run a CLI `many-ai-cli` does not wrap out of the box — including one it deliberately excludes here? You can register it yourself; see [Custom providers](#custom-providers-power-users) below.

The install-status list (first-run screen, and Settings → AI CLI integrations) can check each CLI's version and update it from the Hub — on demand only, never on startup or on a schedule. Update runs the command from that provider's own "Version and update" settings, showing you the exact command in a confirmation dialog first; a CLI with a running session cannot be updated until the session ends. The bundled 7 providers ship with a default update command, except Cursor Agent CLI and Command Code, which default to update *off* because updating can ask you to log in again. Change any provider's update command, or turn it on for a CLI you added yourself, in Settings → AI CLI integrations → edit → *Version and update*. This only ever sees a CLI the Hub itself launched or found on `PATH` — a copy running in a terminal window you opened yourself is invisible to it.

---

## Features

- **Unified approval panel** — approve/reject Claude Code, Codex CLI, GitHub Copilot CLI, Cursor Agent CLI, Grok Build CLI, and opencode prompts from the browser
- **Batch approvals** — answer multiple numbered questions from one action bar and submit them together
- **Approve all** — while you are at your desk, the Hub answers every approval prompt of the sessions you choose (or of all sessions) with "approve once". Turn it on from a card's right-click menu, or Settings → Approval Buttons → "Approve all (every session)". It works like each AI's own skip-permissions mode (for example Claude's bypassPermissions), which the vendors recommend only in isolated environments. High-risk prompts (`rm -rf`, force push, `sudo` and the like) still wait for your answer. For Claude Code and Codex it answers only while the CLI's own transcript shows a tool call waiting for an answer; a prompt that is only on the screen (numbered choices, the folder-trust question at startup) waits for you. Risk is judged from the text on the screen, so a prompt whose full content cannot be confirmed may let a dangerous action through. Only a dashboard operation can turn it on, and only while a dashboard is open; the per-session credential an AI inside a session holds cannot reach the switch. The dashboard's proof is not a strict barrier: a local program holding the Hub token can produce it, but that token can already type into any session. It turns off when no dashboard is open for 1 minute or when the Hub restarts; a dashboard left open elsewhere (a phone, for example) keeps it on. It never picks a "don't ask again" option, and ACP providers (Antigravity) are excluded
- **Real-time PTY output** via xterm.js over WebSocket
- **Chat history and multi-pane view** — read a bubble-style conversation history, search/filter it, or place it beside the live terminal in a Multi pane
- **Multi-pane tab** — watch multiple live sessions at once in a configurable grid
- **Detached Session Grid** — pop AI or Shell sessions out into a separate browser window as a standalone grid view; the Hub keeps managing approvals and session state
- **Tabs in their own window** — right-click a tab (Chat, Files, Git, Review, History, Approvals, Subagents, Multi) or the work memo button and choose "Open in new window" to keep that view on another monitor; session-specific views can follow the session selected in the main window or stay pinned. File previews can also open in their own window (🗗 in the preview dialog, or "Open in new window" in the path menu), and later files reuse that window
- **Shell sessions** — spawn a plain interactive shell (PowerShell / bash / sh) as a regular Hub session alongside AI sessions; AI-specific features (approval injection, Chat, token bar) are automatically disabled for shell sessions
- **Files tab** — browse project files, preview Markdown/code, copy paths, create folders, save text files with conflict detection, rename/move, and delete empty folders from the Hub
- **Git view** — inspect branch history, commit details, changed files, diffs, fetch refs, and run `git pull --ff-only` without leaving the Hub
- **Commit all** — stage all current working-tree changes and create a local commit after an explicit review step
- **Light orchestration API** — a conductor session can spawn child AI sessions, share `~/.many-ai-cli/orchestration/<id>/board.md`, and keep child work isolated in git worktrees by default
- **File and image attach** — paste or drag-and-drop images and files into the terminal session
- **Raw-log shortcuts** — from a session's raw transcript, copy its full path or open the containing folder in the system file manager
- **Voice input** — dictate prompts through the browser's built-in speech recognition
- **PWA + opt-in Web Push** — on a phone or tablet, add the Hub to the home screen (see *Using from a smartphone* below) and receive approval notifications after explicitly enabling push in Settings. On the PC that runs the Hub, open the dashboard from many-ai-cli each time: there, a bookmark or an app installed from `127.0.0.1` shows "not signed in" (see *Security / Privacy*)
- **Finished-run notifications** — desktop notification and sound also fire when a session finishes a run and goes back to idle, not only for approvals; mute it per session with the bell on its card, or turn it off entirely in Settings
- **Approval pattern profiles** — keep official remote-synced trigger phrases separate from local custom edits
- **Server-side user preferences** — keep voice, notification, favorites, session order, spawn defaults, and avatar settings in `config.yaml`
- **Spawn new sessions** from the UI (`/api/spawn`), optionally with an initial instruction typed into the new-session panel so the CLI starts with a task already in hand
- **Launch OpenCode with approvals off** — the spawn panel can start an OpenCode session that runs unattended, and the spawn risk summary says so before you confirm
- **Stale-binary warning** — if you replace the executable while the Hub is running, the dashboard tells you the process is still on the old build instead of leaving you to wonder why a fix did not take effect
- **Live workflow progress** — agents done/total, elapsed time and the agent tree are computed by the Hub and shown on the session card and in the workflow view, with an optional Web Push when a run finishes
- **Model picker with Ollama routing** — pick Anthropic / OpenAI / Ollama Cloud / Ollama Local models from the spawn form; the Hub auto-injects the right `ANTHROPIC_*` / `OPENAI_*` env vars per session, no shell setup required. If the Ollama daemon runs on another host, set `ollama.base_url` in `config.yaml`
- **Personal memo drawer** — jot next-step notes from the sidebar, grouped by project; check them off, edit them in place, or launch a new session with a memo's text as the initial prompt. A file path can also be saved in one click with "Save to work memo" in the path menu

## Light orchestration

`POST /api/sessions/:id/spawn-child` lets a conductor session create a child session with a role, provider, model, initial prompt, and optional cwd. The Hub creates `~/.many-ai-cli/orchestration/<orchestration_id>/board.md`, injects the board path into the child prompt, and watches the board for appended progress and `## DONE <role> session=<child_id>` markers.

By default, child sessions run in separate git worktrees under `.many-ai-cli/worktrees/<orchestration_id>/<role>` when the parent cwd is a git repository. The Hub does not auto-merge child branches; the conductor or user decides what to merge after reviewing the board and branch.

Claude Code and Codex children are handed their first instruction as a launch argument, so the Hub never types into a screen it cannot read: the CLI keeps the instruction through its own startup questions (folder trust, update notices) and starts on it once they are answered. A conductor started with the Orchestration button, and a session started with a first instruction (for example a handoff), get theirs the same way. Other CLIs have it typed in once their input box appears; if such a CLI shows an approval prompt first (for example a folder-trust question), the Hub types nothing into it, tells the board (and the conductor) that the instruction was not delivered, and the conductor sends it again with `many-ai-cli orchestrate send` after you have answered in the child session. On Windows, when the CLI is started through `cmd.exe` (which cuts an argument at its first newline) or the instruction is very long, the argument is a one-line pointer to a private file under `~/.many-ai-cli/tmp` that is removed when the session ends. As with headless sessions, the instruction can be read from the machine's process list while the CLI runs.

For a Claude Code or Codex child, the spawn confirmation dialog also shows **Register this folder as trusted in** *the CLI*, ticked by default. Approve with it ticked and, right before the child starts, the Hub records trust in the same file, for the same folder and in the same form the CLI itself writes when you answer yes to its trust question — a `projects` entry with `hasTrustDialogAccepted: true` in Claude Code's `.claude.json`, or a `[projects.'<folder>']` table with `trust_level = "trusted"` in Codex's `config.toml` (the subscription profile's copy when the child runs under one) — so the child starts without asking. Like the CLI, it records the repository the child's folder belongs to (the main repository for a git worktree), or the folder itself outside git, so approving a child in a subfolder trusts the whole repository. Nothing is written when the CLI already has an entry that decides the folder, or, for Codex, when the folder, its repository or any folder above them is marked untrusted (whatever the letter case); the one entry that is changed is a Claude Code entry nobody has answered yet (`hasTrustDialogAccepted: false`, the value Claude Code starts every entry with), which is set to `true`. Nothing is registered when the repository would be your home folder or a drive root, or when the folder is a network (UNC) path. Only your approval in the dialog can ask for this, never an AI's spawn request, and if the write fails the child starts anyway and asks in its own session. With the box unticked, or when no dialog is shown, the child waits on its trust question; the board (and the conductor, when there is one) is told once that it is waiting for you — on this or any other startup screen — and the instruction starts as soon as you answer in the child session. Until then the Hub types nothing into the child: `many-ai-cli orchestrate send` returns an error instead, and the wait does not count toward the child's timeout.

Later too, the Hub types nothing into a child while it shows an approval prompt: text typed then would answer the prompt in your place. `many-ai-cli orchestrate send` returns an error (`session_waiting_approval`) instead, and the conductor sends again after you have answered.

A conductor can use `many-ai-cli orchestrate close --role <role> [--id <child session id>]` to close only its own children, even while they are working; without `--id`, it closes the newest child with that role. Closing follows the dashboard ✕ path, frees the child’s slot, and records the conductor’s action and the child’s previous state on the board.

A child's permissions come in three tiers, chosen with `permission_preset` on the launch request (and in the spawn confirmation dialog). `attended` adds nothing, so the child's approval prompts arrive in the Hub for you to answer. `bounded` asks nothing but allows only what is on a list — Claude runs with `--permission-mode dontAsk` plus `--allowedTools`, Codex with `--ask-for-approval never --sandbox workspace-write`, Copilot with an `--allow-tool` list (Copilot has no auto-deny, so a tool outside the list still prompts, and you answer that prompt in the Hub). `full` is full access. A list alone cannot limit what an allowed command runs — a test or a package script the child edited, or a Git hook — so the built-in bounded allowlist depends on whether the child's commands run in a sandbox. On macOS, Linux and WSL2 a bounded Claude child runs its shell commands in Claude Code's sandbox: they write only in the child's working folder and cannot reach the network, and Go builds use a build cache of the session's own. Its list covers reading, editing, `go test` / `go vet` / `gofmt` / `bun run check`, and `git status` / `git diff` / `git log` / `git add` / `git commit -m` (a commit takes its message on the command line, `-m` or `-am`, and `git add` / `git commit` never take `--pathspec-from-file`). Claude Code adds a project's own sandbox lists to the session's, so if a `.claude/settings.json` or `.claude/settings.local.json` between the working folder and its Git root widens the sandbox (`sandbox.excludedCommands`, or an `allow…` entry under `sandbox.filesystem` or `sandbox.network`), the bounded Claude child is not started and the reason is shown; choose another tier or remove that setting. On Linux and WSL2 the sandbox needs bubblewrap and socat; without them Claude Code refuses to start the child rather than run it unsandboxed. A test that needs the network or a cache outside the folder fails in the sandbox. Without a sandbox — Claude on native Windows, and Copilot — the list keeps reading and editing (Claude also keeps `git add` and `git commit -m`; Copilot asks you before every `git add` and `git commit`), and the child's Git commands run no repository hooks; Claude still runs the read-only forms of `git status` / `git diff` / `git log`, and Copilot asks you about anything else. Everywhere, Claude's file tools stay in the working folders. A bounded Codex child can read files outside its working folder, the Hub's own folder included; its sandbox keeps it off the network, so what it reads cannot be used to reach the Hub. `git push`, `git reset`, `git clean` and `rm` are left out on purpose, and `orchestration.bounded_allowed_tools` (a per-provider list) replaces the built-in list; with any list that is not empty, Claude still gets the sandbox and the file-tool limit. An unattended child — a conductor's `orchestrate spawn`, or a relay child — takes `orchestration.child_permission_default` when the request names no tier; that default is `full` today, and setting it to `bounded` moves unattended children to the narrowed tier. Grok, Cursor Agent and OpenCode have no way to run unattended without granting everything (OpenCode's unattended mode, `--auto`, runs any command a deny rule does not name), so asking for `bounded` there starts a full-access child and the confirmation dialog says so.

A session can also run without a terminal at all. `execution_mode` takes `interactive` (a PTY and the CLI's own TUI — what every session is by default), `headless` (the CLI's own non-interactive mode: `claude -p`, `grok -p`, `cursor-agent -p`, `opencode run`, `copilot -p`, `command-code -p`), or `auto`, which picks headless when nobody is watching the session and the CLI supports it, and interactive otherwise. A headless session gets its instruction at startup instead of typed into a prompt, has no input box (the CLI closed its input when it started), and finishes when the process exits — exit code 0 is completed, anything else failed. With the `claude-stream-json` format (the built-in Claude definition), a run whose final result reports an error is also failed, even on exit code 0. Stop one by closing its card, which ends the whole process tree. Asking for `headless` on a CLI that has no such mode is an error, never a quiet downgrade to an interactive session that would then wait for someone to type. **Codex is not headless-capable here**: `codex exec` rejects the approval flag every unattended Codex child is started with, so a definition for it would only build a command line that fails to parse. Any other CLI with a print mode can be added without a new build — register it with `--headless-arg` (see [Custom providers](#custom-providers-power-users)), or give its `custom_providers:` entry in `config.yaml` a `headless:` block:

```yaml
custom_providers:
  - id: my-cli
    command: my-cli
    headless:
      args: ["--print", "--output-format", "text"]  # the flags that select its print mode
      format: text        # "text" = show its output, let the exit code decide the outcome
      prompt_via: arg     # "arg" (first positional, right after args) or "stdin"
```

Model, effort and permission flags are never written into that block: they are appended by the same code an interactive launch uses, so the two modes cannot drift apart.

You can also start a child yourself: every AI session card has a 🌱 button that opens the derive dialog. Pick **child**, choose the role, CLI, subscription profile, model, effort, execution mode and permission tier, edit the first instruction, and press Start. A child started this way raises **no spawn confirmation** — pressing the button is the approval — and runs at the `attended` tier, so its approval prompts arrive in the Hub's approval panel like any session you started yourself. The depth and child-count limits apply exactly as they do to a conductor's spawn. The dialog shows the permissions the child will actually start with, so switching CLI or tier shows you what changes before you commit. Tick **use this tier for this role next time** to keep the tier you picked for that role: the derive dialog opens with it selected the next time you pick that role, and so does the spawn confirmation dialog the next time an AI asks for a child of it. Only that checkbox writes the memory — an AI's own spawn request cannot — and unticking it forgets the role again. The same dialog's other kind, **handoff**, is described under [Session handoff records](#session-handoff-records).

Known limits: this is intentionally lightweight. Board changes are detected by 2-second polling; delivery follows `orchestration.board_notify_mode` (`soft-notify` by default for badge-only, `queue-until-idle` to hold delivery until the session is idle, `interrupt` for immediate Enter-backed inject). Child sessions default to full permission bypass for unattended work (`orchestration.child_full_bypass`, default `true`): codex children start with `--sandbox danger-full-access --ask-for-approval never`, and the others start in their own CLI's bypass-permissions equivalent. A conductor's spawn still waits for a human confirmation (`orchestration.spawn_confirm_mode`, default `on`); relay children skip it, inside a relay you approved (see the relay loop below). Setting `child_full_bypass` to `false` stops the auto-confirmation of high-risk permissions, but relay children then stall on approval prompts with nobody there to answer them. Completion depends on the child writing `## DONE <role> session=<child_id>`, and there is no job DAG, retry queue, or automatic merge.

The spawn confirmation shows where the child will run: a new worktree, and of which repository, or the requested folder itself with the reason (worktrees turned off, not a Git repository, or the same tree was asked for). A conductor can ask for a folder outside its own with `--cwd`: the confirmation shows the folder the request resolves to, and approving starts the child there, so a conductor in your home folder can start one in a project. Even with approval the Hub refuses credential and tool-settings folders (`.ssh`, `.claude`, `.aws`, browser profiles, gcloud and the like) and the folders above them, your home folder itself, a drive root, network and device paths, and a worktree of a repository at your home folder or a drive root. With confirmations turned off, a child stays inside the parent's folder. A full-access, bypass or headless child can be approved only from a dashboard opened with the token (see [Security / Privacy](#security--privacy)); otherwise its confirmation keeps waiting.

### Orchestration relay loop

The relay loop runs one plan through implementation → review → fix, one C at a time, under Hub control. It keeps the conductor out of the child-session loop: Hub starts the role sessions, reads their progress and review files, and stops or advances the relay from the recorded verdict.

There are two entry points:

- Conductor CLI: `many-ai-cli orchestrate relay --plan docs/local/plan_example.md` (pass `--impl provider[/model][@effort]` and `--review provider[/model][@effort]` when no role mapping is configured; `--strong provider[/model][@effort]` is optional). The `@effort` part is the child's reasoning effort and is optional; `--execution-mode` sets one mode for every role and `--permission` sets one permission tier for every role. `many-ai-cli orchestrate spawn` takes `--effort` / `--execution-mode` / `--permission` for a single child. `--help` is the authority on the accepted values. A headless Claude child is paid by your plan login unless `--billing-mode api-key --billing-profile <id> --max-budget-usd <amount>` asks for API key billing for that one run. API key billing is available only after you create a profile in the private `~/.many-ai-cli/headless-billing.json`: each profile names the command you already use to fetch a key and the largest budget one run may use (`max_budget_usd`, required); the Hub never runs the command or stores a key. A run's budget must be above 0 and no larger than that limit, and is passed to Claude Code as `--max-budget-usd` so the CLI stops the run there (by its own estimate, so it can go slightly over). The request always waits in the spawn confirmation dialog, whatever the confirmation setting, and the approval must carry the dashboard's proof (its signed cookie and same-origin headers); a request with only the Hub token is refused. That proof is not a strict barrier: a program on your machine that holds the Hub token can obtain it as well, so what limits the spend is that API key billing exists only for a profile you wrote, and the limit you wrote in it. That limit caps each run, not the total: a program holding the Hub token can start as many runs as it likes, each up to the limit. A plan login run (without a non-empty `ANTHROPIC_BASE_URL` from the environment and `env` of your own user Claude settings) does not use an API key: a non-empty `ANTHROPIC_API_KEY` in the environment is removed from that run's environment, and the run's own `--settings` always sets `apiKeyHelper` and `env.ANTHROPIC_API_KEY` to empty for that run only, so a key in your user or project Claude settings is not used (your settings files are not changed; managed policy settings rank above `--settings` and are not overridden). If you used headless children with an API key and no plan login, log in to your plan, or create a profile and approve API key billing per run; relay children cannot use API key billing. A plan login run whose arguments already pass another `--settings` stops before it starts, with the reason on its card. A run whose `ANTHROPIC_BASE_URL` is non-empty in the end, taken from the environment and then your user Claude settings (`settings.json`, then `settings.local.json`, in `CLAUDE_CONFIG_DIR` or `~/.claude`; a later empty value counts), is a local model route or your own gateway and keeps its key and settings as before. A user settings file that cannot be read counts as no gateway. A gateway written only in a project's `.claude/settings.json` or `.claude/settings.local.json` does not count, because anyone can write those into a repository, so that run's key is switched off: put your gateway in the environment or your user Claude settings instead.
- Hub UI: open the relay dialog from a conductor session card or the orchestration dashboard. Its role table sets the CLI, model, subscription profile and permission tier per role, and remembers them for the next relay.

A relay that a conductor starts with `orchestrate relay` asks you once before it starts: the confirmation lists each role's CLI, permission tier and folder, marking full access as dangerous. Rejecting it, or no answer within 10 minutes, starts nothing and puts the board card and its slot back; after you approve, its children start without asking again, within what you approved. Resuming such a relay after a Hub restart asks again. A relay you start from the Hub UI does not ask.

The default is a dedicated git worktree on branch `many-ai-cli/relay/<orchestration_id>`. Each C is committed there; Hub never auto-merges it, so review the branch and merge it into your own branch when you are ready. Multiple relays can run from one parent, subject to the automatic child limit `orchestration.max_children_per_parent` (default 10, enough for five ordinary relays; adjustable from 1 to 256 in Settings). Individually approved children and children launched directly from the UI allow 256 per parent, independently of the automatic limit and its aggregate session budget. Limits count open children, including completed children not yet dismissed, and reserved slots. The exception is a headless child that completed: its card stays to show the final progress, but its process has exited, so it no longer counts (a headless child that failed or disconnected counts until you close it). Existing saved limits are preserved. If two relays edit the same file, resolve that conflict when merging.

The normal two-tier path uses a cheap implementation model and an optional stronger implementation model. After two failed review rounds by default, or when a plan C is marked `[strong]`, Hub can hand that C to the strong role if a child slot is available; use a limit of 6 or more when planning to run two such relays concurrently. `--same-tree` is an explicit escape hatch: the children edit the user's working tree directly, so no other AI or user should edit that tree in parallel.

Relay roles can run headless too, and there the shape is one process per instruction: the Hub starts a worker with that instruction as its prompt, the process exiting says the instruction is finished, and the next instruction starts a new worker. A `## DONE <role>` line is no longer required on that route (the exit replaces it), while the reviewer's `verdict:` line still is, because that is the decision the relay acts on. The standing context an interactive worker was told once at spawn travels with each instruction instead. `orchestration.relay_execution_mode` (`auto` / `interactive` / `headless`, unset = interactive) is the default for roles that name no mode, and `--execution-mode` overrides it for one run; a role whose CLI has no headless mode is refused when the relay starts rather than quietly run interactively. A Hub restart cannot reattach to a headless worker, so such a relay stops with `hub_restart` — a resumable reason, so resuming it starts a fresh worker that continues from the git history.

A relay stops for a round limit, timeout, missing verdict or review file, blocked verdict, child exit, or the Stop button. Its `relay.json` state is restored after a Hub restart and can be resumed when the stop reason is resumable. Completion and stopping produce a relay notification. The working files live under `~/.many-ai-cli/orchestration/<orchestration_id>/` (`board.md`, `child-<id>.md`, `review-c<k>-r<r>.md`, and `relay.json`). This remains a lightweight sequential runner, not a general job DAG: one plan's C entries are processed in order.
- **Unified launcher (Windows / Linux / macOS)** — `many-ai-cli-launcher` connects to a Hub via saved profiles and opens your default browser: SSH `serve` / `tunnel` profiles work on every OS, and WSL profiles start a Hub inside WSL on Windows
- **Remote server over SSH** — Linux binaries and SSH remote operation remain in the v0.10.0 release scope; official Docker images, container builds and automatic updates are unsupported for v0.10.0
- **Clean transcript generation** — write readable `.txt` transcripts automatically, or regenerate them with `log-clean`
- **Language switching** (English / Japanese / Vietnamese)
- **Local-first UI** — Hub HTTP/WebSocket server binds to `127.0.0.1` only; no telemetry from `many-ai-cli` itself
- **Remote access protection** — Settings → "Remote access protection" offers a **Revoke all access** kill switch (regenerates the token and auth cookie when a device is lost), an **optional PIN** (off by default, with lockout) required for every connection except the dashboards the Hub opens itself and the many-ai-cli commands and launcher on this machine; a relay such as socat or a reverse proxy cannot skip it, and **notifications** when a new device connects or wrong PINs lock PIN entry
  - PIN expiry or logout disconnects remote screens using that PIN session. Changing, enabling, or disabling the PIN disconnects existing remote screens; reconnect and authenticate again as required. Running AI/terminal sessions and local screens stay connected. Input already accepted by the Hub finishes before the screen closes; new input and screen data stop when authorization expires.
- **Multiple subscriptions per provider** — seven CLIs in one Hub; Claude, Codex, Grok, and opencode can stack extra paid plans per session. The Settings → Usage view shows remaining quota per profile for Claude, Codex, and Grok (see below)

## Multiple subscriptions per provider

Seven AI coding CLIs share one dashboard. Four of them — Claude Code, Codex CLI, Grok Build CLI, and opencode — can attach more than one subscription each, so two sessions can use two plans at the same time. Copilot and Cursor stay on a single login (their credentials are not relocatable). The official CLIs still remember one *default* login; the Hub points each session at a different config directory.

This is **not an API key router**. It does not pool metered API keys to make requests cheaper; it spreads the sessions you already run across the monthly subscriptions you already pay for. It is also not a way around a plan's usage limit — before stacking several of your own accounts with one vendor, read the warning under [Security / Privacy](#security--privacy).

**Remaining quota** is the breakdown of that stack, not a separate product. The Settings → Usage view lists each profile and, for Claude (5h / 7d), Codex, and Grok, the remaining figure. Copilot, Cursor, and OpenCode stay as links to the vendor page — Cursor Agent CLI in particular has no local file or command that reports remaining quota (checked on the Free tier), so it cannot be detected. Numbers are read when you open that view, not on a timer; Claude may run a one-turn probe if nothing is already reporting. For a profile whose login cannot be confirmed, the last retrieved values are still shown, marked as not up to date together with the time they were retrieved.

**How it works.** Every supported CLI selects its configuration directory from an environment variable. `many-ai-cli` creates one directory per profile under `~/.many-ai-cli/subscriptions/<provider>/<dir>` (a short `p1`, `p2`, … name kept apart from the id, because some CLIs build length-limited socket paths inside it; profiles added before this keep their id as the folder name) and sets that variable when it launches the session. The official CLI does its own login and owns the credential inside that directory. The profile manager excludes provider login files. The profile entry in `config.yaml` contains the id, display name, folder name, plan label, enabled flag and the hand-written options described below (`profile_dir`, `settings_sync`, `profile_owned_keys`, `default_wins_keys`).

| Provider | Variable used | Status |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR` | supported |
| Codex CLI | `CODEX_HOME` | supported |
| Grok Build CLI | `GROK_HOME` | supported |
| opencode | `XDG_DATA_HOME` (OpenCode 2 also `XDG_CONFIG_HOME`, `OPENCODE_CONFIG_DIR` and `XDG_STATE_HOME`) | supported — see the note below |
| GitHub Copilot CLI | — | **not supported**: the token lives in the OS credential store, so `COPILOT_HOME` moves the config but not the login |
| Cursor Agent CLI | — | **not supported**: the token lives in `~/.cursor/cli-config.json` and no environment variable relocates it |
| Command Code | — | **not supported**: no profile directory is wired up. Remaining quota is not read either, and that is independent of the profile question — its own files record per-message token counts and cost, but no limit, remaining amount, or reset time exists to read (measured 2026-09-20) |
| An AI CLI you added | the variable you enter | supported when you enter one — see below |

**An AI CLI you added.** Whether more than one account may be used differs by company and plan, so for a CLI you registered yourself the choice is yours. In **Settings → AI CLI integrations**, enter the environment variable that moves that CLI's settings folder in **Config folder variable** (in a definition file: `launch.config_dir_env`). The CLI then appears under **Subscriptions** with a warning that you use several accounts at your own risk. It works the same way as for the built-ins — only the folder moves, and no sign-in data is read or copied — with three differences: nothing of your own settings is copied into a new profile, **Log in** starts the CLI as is (or with the definition's `login.args`) so you sign in inside it, and there is no **Check**, because many-ai-cli knows no sign-in status command for it. This separates accounts only when the CLI stores the sign-in itself in that folder: a CLI that keeps its sign-in in the OS credential store stays on one account whatever variable you enter, so check the CLI's own documentation first. If the CLI has no such variable, leave the field empty; a variable the Hub uses itself (such as `PATH`, `HOME` or `USERPROFILE`) is refused.

**Using it**

1. Settings → **Subscriptions** → type a display name → **Add**. This only creates an empty directory; nothing is signed in yet.
2. Press **Log in**. A short-lived session opens and runs the CLI's own login command (`claude auth login`, `codex login`, …) with that directory selected. Complete the vendor's normal sign-in.
3. Press **Check** to confirm the profile is signed in. The status line shows the plan when the CLI reports one; your account address is never requested or displayed.
4. When a provider has two or more profiles, the spawn form gains a **Subscription** selector. `Default CLI login` — the first entry — behaves exactly as before, and `auto` picks one of the enabled profiles in turn (the session records which one was actually chosen, not the word "auto").

**What a profile changes.** For Claude Code, Codex and Grok the variable switches the CLI's *whole* configuration directory, so the settings, global memory file, skills, commands and conversation history split along with the login. opencode is the exception. With OpenCode 1 only its credential store and conversations move, so config and skills stay shared. With OpenCode 2 the profile also gets its own settings and state folders (`config` and `state` inside the profile; `OPENCODE_CONFIG_DIR`, which OpenCode 2 reads its settings from instead when it is set, points at the same `config/opencode` folder, so one set in your environment is not shared by the profiles) and its own background server port, which the Hub assigns once (from 28895 up, one per profile), so a profile session and an OpenCode you start yourself no longer fight over the same port. An interactive OpenCode 2 session with a model chosen in the Hub starts with `--standalone` instead, a server of that session's own that reads the session's settings, because a background server that is already running keeps the ones it started with. So the chosen model and the **Don't pass my own skills and global instructions** switch below are sure to apply to that session; a session without a model uses the background server as before, unless its profile has that switch on (see below). Your global `~/.config/opencode` is not copied into the profile. The Hub picks the OpenCode 1 or 2 behaviour from `opencode --version`; a version it cannot read is treated as OpenCode 1.

**Keeping your own skills and instructions away from the model (OpenCode).** OpenCode finds skills in `~/.agents/skills`, `~/.claude/skills` and the `.agents` / `.claude` folders above the working folder, and reads Claude Code's global `CLAUDE.md`, and it sends the skills' names and descriptions to the model. Each OpenCode profile in Settings → **Subscriptions** has a **Don't pass my own skills and global instructions** switch; it is on for a new profile and off for profiles that existed before. A session of such a profile starts OpenCode 2 with `OPENCODE_DISABLE_CLAUDE_CODE=1` and a rule appended to `OPENCODE_CONFIG_CONTENT` that hides every skill (your own JSON in that variable is kept). The working folder's `AGENTS.md` and `CLAUDE.md` are still read, and so are the Hub's approval rules. A session of such a profile (interactive or headless) also starts with `--standalone`, a server of its own, so it never joins a background server that another session of the profile started without the switch. When you flip the switch, the profile's background server is stopped (`opencode service stop`) before its next launch; a session already open keeps the setting it started with until you close it. A profile with the switch on does not start with OpenCode 1, with a version the Hub cannot read, or when `OPENCODE_CONFIG_CONTENT` holds something other than a JSON object — it stops rather than pass them.

**What a new profile inherits.** Claude, Codex and Grok copy selected preferences from the default settings file. Rule files and the shared skills, commands or prompts directories follow the linking rules below.

- **Only recognized preference names and values are synchronized.** Examples include supported models, Claude's theme and reply language, and Codex's approval policy. The reply language (`language`) is carried only when it is a short language name such as `Japanese` or `pt-BR`. Configure MCP servers, HTTP headers, environment variables, credential helpers, custom hooks and workspace trust in each profile. Older versions could copy these settings, including credentials written directly in them. Review existing profiles and rotate any key shared with an unintended account.
- Values are copied from parsed settings. Comments in the default settings file are excluded.
- Permission limits, sandbox settings, environment settings and similar policy are not copied automatically. A profile that lacks them shows "Safety settings missing"; **Copy from default settings** lists the setting names (never values) and copies them once you confirm. Sessions wait until the policy matches. **Log in** is not blocked by this. If you change the default later, the same button brings the profile back in line. This check also runs with `settings_sync: false`.
- **Per-profile controls** in `~/.many-ai-cli/config.yaml` apply to supported preferences. `settings_sync: false` applies the same filter on first use and skips subsequent sync. `profile_owned_keys` keeps a supported preference local. `default_wins_keys` lets the default update a supported preference the profile normally owns. The dashboard preserves these hand-written options.

  ```yaml
  subscriptions:
    claude:
      - id: work
        name: Work
        profile_owned_keys: [effortLevel]
        default_wins_keys: [theme]
      - id: personal
        name: Personal
        settings_sync: false
  ```

- Claude's two browser onboarding flags are seeded only when the profile has no state file. Each Grok profile manages its own trusted folders.
- **Directories are linked** (a junction on Windows), so a skill you add later reaches every profile at once. Files are copied, because the CLI rewrites them and a link would push a profile's edits back into your default directory.
- **Rule files are the one exception**: if your default `CLAUDE.md` (or `AGENTS.md` for Codex/Grok) is itself a symlink, a profile gets a symlink to the same resolved target instead of a copy, so editing the original reaches every profile with no re-seed. If the link cannot be made (Windows without Developer Mode), it falls back to a copy and `many-ai-cli doctor` says so. Replace the link with a regular file if you want that profile's rules to diverge from the default — it is never overwritten.
- **Provider login files are excluded.** Profiles skip `.credentials.json` and `auth.json`. <!-- secrets-scan: allow .credentials.json -->
- Writes land only under `~/.many-ai-cli/subscriptions/`; your `~/.claude`, `~/.codex` and `~/.grok` are read and never written, and `many-ai-cli uninstall` removes everything this creates. The one exception is folder trust for a child session (see [Light orchestration](#light-orchestration)): approving a child with **Register this folder as trusted** ticked adds one entry to that CLI's own file — `~/.claude.json` or `~/.codex/config.toml` for the default login, the profile's own copy under a profile — and `many-ai-cli uninstall` does not remove it from the default login's file (a temp file an interrupted write leaves beside `.claude.json` is removed the next time the Hub starts).
- Apart from those settings files, later changes to your default directory are not followed automatically. `many-ai-cli doctor` reports what your default has that a profile does not, and for the synced settings files it names the keys that differ from your default — never their values.

**Browser integration follows the directory too.** Claude in Chrome keeps its enabled state inside the configuration directory. That "enabled by default" preference is one of the things carried into a new profile, but actually reaching the browser is a separate matter. The native-messaging registration it writes is a single per-user slot shared by every Chrome profile and by Edge, so whichever configuration directory enabled it last is the one the browser talks to, and enabling from another profile moves the slot rather than adding one. The browser extension also has to be signed in to the same Claude account as the session. In practice one configuration directory owns the browser at a time; two accounts cannot drive it in parallel. The Hub reads the Chrome registration for comparison. Claude Code manages changes to it.

**If Chrome stops working after a profile switch**, run `/chrome` in that profile and check the extension account and connection. On Windows, macOS and Linux, the Hub displays a notice when the Chrome registration points elsewhere, is missing or cannot be verified. You can also run `many-ai-cli doctor`. A matching registration does not prove connectivity.

When the session is idle and its conversation ID is known, **Reopen with Chrome** continues the conversation in the same profile and working directory. The original stays open and subsequent messages are saved separately. If the button is absent or you want to keep one history, finish the current task, exit Claude Code and run `claude --chrome --resume` with the same configuration and working directory, then select the conversation. This can move Chrome integration away from another profile. If the extension is still missing, restart Chrome and reconnect through `/chrome`.

`XDG_DATA_HOME` (and, for OpenCode 2, `XDG_CONFIG_HOME` and `XDG_STATE_HOME`) are generic variables rather than opencode-specific ones, so other XDG-aware tools the agent runs *inside that session* also read and write under the profile directory. Your shell is untouched. opencode has no dedicated variable today; if it grows one, this switches to it.

**Removing a profile** unregisters it from `many-ai-cli` and leaves the vendor credentials in place. Deleting the credentials as well is a separate, explicit confirmation, and it is never applied to a directory you pointed at yourself with `profile_dir`.

If you never open this section, nothing changes: sessions launch with the environment they always had, byte for byte.

---

## Custom providers (power users)

Beyond the [seven built-in CLIs](#supported-providers), you can register your own AI CLI in either of two ways: ask your AI to add it with `many-ai-cli provider add`, or add it yourself from the Hub UI.

**Ask your AI to add it.** Tell the AI in a many-ai-cli session which CLI you want. The AI reads `many-ai-cli provider add --help`, looks up the CLI's own flags and terms of service, shows you what it found, and registers it. There are four commands:

```
many-ai-cli provider add --id my-agent --command <your home>/bin/my-agent-wrapper --label "My Agent" \
  --arg --interactive --headless-arg -p --approval-option "Allow once"
many-ai-cli provider add --definition my-agent.json    # a whole definition file; the options above replace its values
many-ai-cli provider list
many-ai-cli provider test my-agent
many-ai-cli provider remove my-agent
```

`--id` is lowercase letters, digits, `.`, `-` and `_` (not a built-in id, `shell`, `common`, `declarations` or `confirmations`; one registered as `confirmations` before this rule keeps working but cannot be read again from the dashboard); `--command` is an executable on PATH or an absolute path, for example a small wrapper script that sets up the CLI's home folder. `--arg` is repeatable and sets the interactive launch arguments. `--headless-arg` sets the arguments of its non-interactive mode. `--approval-option` is the option text the CLI prints on its own approval prompts, exactly as printed (repeatable). `--definition <file>` registers a whole JSON definition instead (the easiest way for an AI to hand over everything it found), and `--model`, `--letter`, `--color`, `--usage-url`, `--slash-source` and `--permission-mode <name>=<arg>,...` set the common items one by one. `provider test` runs the headless mode once, prints the exit code, the seconds taken and the first lines of output, and then lists what the CLI can do: **available**, **unavailable** (not declared; the reason says what to add) or **unsupported** (see below). It also tries what it can: whether the slash command source can be read, whether the declared conversation folder exists and whether the model list command runs. Inside a many-ai-cli session the binary that has these commands is the one in the `MANY_AI_CLI_BIN` environment variable. A separately installed older `many-ai-cli` on your PATH (for example the 0.9.x npm package) does not have `provider add`, `list`, `remove` or `test`.

What a registered CLI gets:

- Everything its definition declares works like it does for the built-in seven: slash command suggestions, model list and model flag, permission modes, usage page link, login command, conversation file location and chat view, approval wording, and use by routines. Settings → AI CLI integrations shows, for each row, how many of these features work and which do not. A feature that is not declared is shown as not set up instead of silently using another CLI's behavior.
- It launches from **+ New Session** in a new session, through the PTY like the built-in ones.
- It can be a child in `many-ai-cli orchestrate spawn --provider <id>` and in a relay role. Headless children need a headless definition (any `--headless-arg`, `--headless-format` or `--prompt-via`); a registered child gets no built-in permission-tier or subscription handling, and the child confirmation dialog shows its display name and hides the permission and model fields.
- Approval detection works like the built-ins: the generic Yes/No/Allow/Deny wording is detected for every registered CLI, and `--approval-option` adds the CLI's own phrases.
- With a Hub running, `provider add` / `remove` go through it and wait up to 120 seconds for your approval on the dashboard. The dashboard shows what would change — the id, the command it may run, its arguments and environment variables — marks auto-approve arguments and permission modes as dangerous, and shows invisible characters as `U+XXXX`; rejecting it, or no answer in time, changes nothing, and at most 8 changes wait at a time. Once you approve, the Hub validates the definition, keeps a backup, reloads, and tells every open dashboard, so the new-session list updates without a page reload. Other open dashboards show a "<name> was added (command: ...)" notice with an **Undo**; the page that added it stays quiet. With no Hub running, the provider file is written directly and the Hub reads it on its next start.
- `provider remove` deletes only a CLI registered through `provider add` or the dashboard (not a built-in, and not one defined in `config.yaml`). A `before-delete` copy stays in the provider's revision history (`many-ai-cli provider backup list <id>`), but restoring a deleted provider from it is not supported: add it again with `provider add`.

**Not supported for a registered CLI.** Two features need code written for each vendor, so a definition cannot provide them and they are shown as unsupported: reading the remaining quota and the sub-agent tree. Subscription profiles work once you enter the CLI's config folder variable (see [Multiple subscriptions per provider](#multiple-subscriptions-per-provider)). A CLI reached over ACP (a protocol some CLIs speak instead of a terminal) is driven by a person only and is refused by every automated path.

**Or add it in the dashboard.** Open **Settings → AI CLI integrations**, or choose **Add AI CLI** after the terminal AIs in the **+ New Session** provider list. Enter a display name and executable, press Validate, then Save. If validation or save fails, the dialog keeps your input so you can correct it. After a save from New Session, the new CLI is selected. JSON editing is not required. Each provider row also has a **Duplicate** action that adds a new CLI using that row as a starting point; the copy's name gets an " (copy)" suffix.

Editing a built-in provider (or disabling/re-enabling it) saves your change as an override on top of the built-in definition; the built-in definition itself is never modified. A field that the built-in definition fills in can't currently be saved empty — for example an empty argument list or an empty text field. The save is refused and the edit dialog names the fields, so you can keep the value or enter a different one. Each save creates a new revision and an automatic backup, so a bad edit or a corrupted file never loses the last good state. Open **History** on a provider row to see revisions and backups, verify a backup's integrity, or restore from it; the same actions are available without the UI via `many-ai-cli provider backup list|verify|restore` and `many-ai-cli provider reset --distributed`. If a provider's config file itself is corrupted, History shows a recovery notice — "This CLI's config file is broken. The broken file has been preserved. Choose what to restore to." — with candidates such as the last readable version of your own config; when the UI isn't reachable, use `many-ai-cli provider recover <provider-id> [revision|--list]`. While a Hub is running, a built-in's definition changes only from the dashboard: the Hub refuses an edit, disable, reset, restore or recovery of a built-in that carries only the Hub token (including these commands), so run these commands for a built-in with the Hub stopped. Manage providers from the dashboard or a terminal outside a wrapped session. A dashboard opened over plain http from another computer can't change a built-in either, because the browser leaves out a request header the check needs; open it through an SSH forward (`127.0.0.1`) or HTTPS for that.

You can also change the letters and the color of an AI's icon in the same edit dialog (**Icon**). Leave both empty to keep the shipped icon. Saving changes the icon everywhere at once (session cards, sidebar, the unified tab bar, chat, Usage) without a reload, and **Reset to distributed default** on the History dialog brings it back. The shape (circle or rounded square) is fixed, the color must be `#RRGGBB`, and the letters are 1 or 2 characters. Instead of letters you can choose a picture (**Choose an image**; PNG, JPEG, GIF or WebP, up to 512 KB — SVG is not accepted). It is cut to the icon's shape, keeps the colored ring, and is saved when you save the AI; **Remove the image** brings the letters back.

**The older way: `custom_providers:` in `config.yaml`.** Still supported; many-ai-cli reads these entries as before and never writes them (`provider remove` refuses them, so remove one by editing the file). Once listed, such a provider spawns and attaches through the PTY exactly like a built-in one, including being counted for approval detection. The rest of this section describes that file form.

```yaml
custom_providers:
  - id: my-cli              # spawn value: lowercase letters/digits/./_/- only; must not match a built-in provider id or the reserved id "shell"
    label: My CLI            # optional; shown in the spawn dropdown in place of id
    command: my-cli --agent  # command line many-ai-cli runs for this provider — see "How command is parsed" below
    approval_pattern_source: <absolute path under your .many-ai-cli config dir>/my-cli-approval-patterns.md  # optional — see "Approval detection" below for the exact rule (no "~" expansion)
```

Leave `custom_providers:` out entirely — the default — and nothing about `many-ai-cli` changes.

**How `command` is parsed.** `many-ai-cli` splits it into an executable plus arguments itself; it never hands the string to a shell. The rules are deliberately small and fixed:

- ASCII spaces and tabs separate arguments; runs of them collapse to one
- `"..."` quotes one argument, or part of one — quoting can start and end mid-argument (`--path="C:\a b\c"` becomes `--path=C:\a b\c`); the quotes themselves are removed
- `""` inside a quoted span is a literal `"` character
- `\` is always a literal character, never an escape — Windows paths (`C:\a\b.exe`) need no special handling
- Nothing else is expanded or interpreted: environment variables (`$X`, `%X%`), `~`, globs, and shell operators (`|`, `&&`, `;`, `>`, `<`) all pass through as literal argument text, because the string never reaches a real shell
- An unterminated quote or an empty command is rejected before anything starts

**Nothing built-in gets attached to a custom provider.** No `--model`, permission-mode/sandbox/ask-for-approval flags, `ANTHROPIC_*` / `OPENAI_*` environment presets, Ollama/LM Studio routing, or subscription profile selection — none of that has a defined meaning for an arbitrary CLI, so the spawn form hides the model field for a custom provider and the Hub never adds any of it. Only `command`'s own arguments and the common `MANY_AI_CLI*` session environment reach the process.

**Approval detection works for a custom provider two ways.** A generic text heuristic — approval-shaped wording and option labels (Yes/No/Allow/Deny and similar) — runs for every custom session automatically, the same as it does server-side for the built-in ones. On top of that, `approval_pattern_source` lets you add your CLI's own trigger phrases: point it at a markdown file with one backtick-quoted phrase per bullet (the same format the built-in `resources/approval-patterns/*.md` files use), and the Hub fetches or reads it once at startup into `~/.many-ai-cli/approval-patterns/<id>.json`, which the browser then loads the same way it already loads the 7 built-in providers' pattern files. The source itself is constrained the same way the built-in pattern-source override is: either an absolute local path under `~/.many-ai-cli/` (no `~` expansion — write the real path) or an `https://raw.githubusercontent.com/...` URL; anything else is rejected. `many-ai-cli doctor` reports whether a configured source has actually synced yet — restart the Hub if it hasn't, and check `hub.log` if it stays missing. The approval-rules block is not written for a custom provider by default. A registered AI CLI gets it when its definition names the Markdown file in the project root that it always reads, with `instructions.rules_file` (for example `AGENTS.md`); the older `capabilities.agents_md_instructions: true` still works and means `AGENTS.md`. Declare it only for a CLI that reads that file as always-on rules. Its sessions then receive the same short block in that file as GitHub Copilot, Cursor Agent, and Grok do in `AGENTS.md`, removed the same way. A CLI reached over ACP never gets a file.

If `command`'s executable is not on PATH, the session ends the same way a missing built-in CLI would (`... not found in PATH`); `many-ai-cli doctor` checks PATH for every configured custom provider without ever running it.

**This is a power-user setting, and it carries none of the review that goes into the built-in list.** The terms-of-service judgment calls described under [Security / Privacy](#security--privacy) — including why Gemini CLI is out of scope — are about the *built-in* provider list only. Whatever CLI you point `command` at is entirely your own choice, and checking that CLI's own terms of service before you wire it in is on you. `many-ai-cli doctor` reports how many custom providers are configured, as a standing reminder; it does not warn you again on every spawn.

### Antigravity over ACP: what is allowed and what is not

Antigravity is **not** one of the seven built-ins. A sample definition ships in [`docs/samples/acp-agent-sample.json`](docs/samples/acp-agent-sample.json); you add it yourself with `many-ai-cli provider add --definition docs/samples/acp-agent-sample.json` (the executable `agy` must be on PATH and you sign in through Antigravity's own flow). A definition with `"connection": "acp"` talks to the official `agy acp` runtime over ACP (stdio JSON-RPC) instead of a terminal, and the Hub **refuses it on every automated path on the server side**: a child spawn, relay, routine, board dispatch, automatic approval and automatic retry all reject it. Hiding a button is not the boundary; the rejection is.

**Starting a conversation.** Choose the CLI in the **+ New Session** list: ACP CLIs come after the terminal AIs, under "Opens in Agent sessions (no terminal)", marked with ↗. Choosing one starts no terminal; it opens the **Agent sessions** screen with that CLI selected (and the folder, if the form has one, filled in), and the conversation starts only when you press **Start** there. The **Agent sessions** button in the sidebar opens the same screen. The list only shows that a definition exists: whether the CLI can start on this machine, or whether you still need to sign in, shows when you start it.

| Can do (a person drives it) | Cannot do (excluded on purpose) |
|---|---|
| A single-user conversation that you start and that proceeds on your own prompts | Unattended background runs, task queues, scheduled runs, a worker pool of Antigravity/Gemini |
| Sign in through the official runtime's own flow; the Hub never reads, refreshes or relays the token | Extracting, reusing or proxying the OAuth token, relaying the auth callback, sharing or rotating accounts |
| Gemini models only (whatever your own plan offers) | Using other vendors' models by posing as a supported IDE |
| Streaming answers, tool progress, file diffs, allow / deny, questions, cancel | A conductor that answers by itself when a session finishes or fails, with no person typing the prompt |
| Listing, loading, resuming and ending conversations | Embedding ACP as the model provider of another agent's own processing loop |
| Several sessions that you start by hand, each in its own working copy | Sending `/usage` on a timer to watch the quota (ask for it yourself, or open the settings screen) |

This table follows the answers Google gave on its developer forum and its ACP documentation (checked 2026-11-16; the terms and FAQ have no effective date we could confirm). It is **not** a certification: Google has not approved many-ai-cli individually, and the terms can change, so check Antigravity's current terms yourself before you use it. Not yet decided, so not offered: driving it from a phone or another machine, answering permission requests automatically in bulk, and using Antigravity's own `/swarm` / `/teamwork` through this tool. **Not verified yet:** what a real `agy acp` answers, the exact sign-in error text, and which session management calls the installed version supports.

### Antigravity in a terminal session: driven by you only

Antigravity's official `agy` CLI can also run in a terminal session, the way Claude Code and Codex do, instead of over ACP. It is **not** a built-in either. A sample definition ships in [`docs/samples/antigravity-terminal-sample.json`](docs/samples/antigravity-terminal-sample.json) (id `antigravity-cli`, so it can sit next to the ACP sample); add it yourself with `many-ai-cli provider add --definition docs/samples/antigravity-terminal-sample.json`. `agy` must be on PATH, and you sign in through Antigravity's own flow: `agy` keeps its credentials in the operating system's credential store, the Hub never touches them, and subscription profiles are not available for it.

The sample sets `"human_only": true`. A terminal provider declared that way is held to the same line as an ACP one, enforced by the Hub on the server side:

- It starts only from the signed-in dashboard. A request that carries only the Hub token (for example `many-ai-cli orchestrate spawn`) and a terminal that runs `many-ai-cli wrap` directly are refused. It is never a child, relay, routine, board or handoff target, never a headless run, and it is left out of those pickers.
- The session takes input only from the dashboard (your typing and your answers to approvals) and the first instruction you gave when you started it. Input the Hub writes on its own (orchestration, relay, scheduled work, git turns, the board) is refused.
- For the terminal sample, updates are off by default. Turn on the update checkbox to use `agy --version` and `agy update` from the dashboard, including Update All. Turning it on does not start an update or a conversation. ACP stays excluded. `many-ai-cli doctor` only checks PATH and `provider test` does not start the CLI.
- A `human_only` definition cannot declare a headless mode or scheduled runs; validation stops it. Interactive permission modes (`permissions.modes` / `permissions.choices`) are allowed so you can pick `agy`'s own mode (`--mode` or `--dangerously-skip-permissions`) when starting from the dashboard.

In the new-session form you type the model name (`agy models` lists the names; the sample lists none, so any name is taken), pick the effort, and choose a permission mode; the sample passes them as `--model {model}`, `--effort {effort}` (`low` to `max`), and `--mode` (`plan` / `accept-edits` / `auto`) or `--dangerously-skip-permissions` (`bypassPermissions`), and names `AGENTS.md` as the rules file, which `agy` reads from the working folder (see [the shared rules guide](docs/manual_shared-skills-and-rules.md)). It declares no approval prompts yet, so only the generic approval wording is detected; buttons for `agy`'s own prompts and the chat view come after its screens have been checked on a real `agy`. The **Raw log** button opens the folder where `agy` keeps its conversations (`~/.gemini/antigravity-cli/brain`, one folder per conversation with the log at `.system_generated/logs/transcript.jsonl`); `agy` does not say which conversation belongs to which session, so it opens the folder rather than one file.

The terms were checked on 2026-12-11. Antigravity's current terms allow running the unmodified harness through its supported interfaces, naming "wrapping it with a third-party user interface" with ACP as the example; a terminal is not named. A Google forum answer of 2026-09-16 read running the unmodified `agy` as a terminal child for a single user, without extracting its token, as acceptable, but a later answer (2026-11-02) reads as asking an integration that does not use the ACP runtime to use an Enterprise plan or an API key. The terminal form therefore rests on weaker ground than ACP. This is **not** a certification: check Antigravity's current terms yourself before you use it. **Not verified yet:** a session against a real `agy`, including whether `--model` and `--effort` take effect in its interactive mode (Antigravity documents them for headless runs).

### Board work opened with no one at the screen: one ACP exception you turn on yourself

One exception to the rule that the Hub refuses an ACP CLI on every automated path can be turned on, for an ACP definition you added yourself: mark it `"unattended_board_runs": true`. Then the Hub may open a conversation of that CLI with no one at the screen, for work the owner of your board handed to one assignee and that assignee's picker (Many Iris) took. A sample ships in [`docs/samples/board-agent-acp-sample.json`](docs/samples/board-agent-acp-sample.json).

- The mark is refused on a built-in, a terminal CLI and a `human_only` definition, and adding or changing it waits for your confirmation on the dashboard, shown with a danger mark.
- It covers opening the conversation and its first prompt only. The Hub writes that prompt from the board's own words for the work (the request's title and the item's reference); the picker cannot add to it. Permission requests wait for you on the dashboard, where the conversation is listed, and every later prompt, cancel and end is yours. Every other automated path (child, relay, routine, automatic approval or retry) keeps refusing the CLI.
- The picker asks through `POST /api/board-runs` and reads how the work went through `GET /api/board-runs/<request_id>`, with its own writer key named in `board-runs.json`, a settings file of its own: a Hub that only opens board work needs no `board.json`, so it writes nothing to the board. The Hub's token does not open these routes, and they answer only a program on the same machine. Each request opens once, in a git worktree of its own. Setup and details: [docs/manual_board-sync.md](docs/manual_board-sync.md) (Japanese).
- A board run tells you, without its words: a permission request goes to ntfy and Web Push, the end of a turn and a used-up paid allowance go to ntfy (the ntfy events `approval` and `done` must be on). When the AI's paid allowance runs out (Anthropic's "credit balance is too low"), its board work stays closed for 24 hours, then one run is tried again. A stopping Hub waits up to 2 minutes for a running turn of board work, but not for one that waits for your answer.
- While a conversation waits for your answer, the **Agent sessions** button in the sidebar shows how many conversations wait; the list puts them first and board work next, and in a conversation the permission requests stay in view at the bottom, also on a phone.
- Use it only for an agent whose terms allow unattended use the way you run it (for example one billed to an API key). **Do not mark Antigravity:** the table above excludes unattended runs for it.

---

## Requirements

Rust and Bun below are only needed to build from source, and Go only for a few historical compatibility tests; users of prebuilt packages do not need any of them.

| Item | Requirement |
|---|---|
| Rust | 1.100.1, including Cargo (source builds; pinned in `rust/rust-toolchain.toml`) |
| Bun | 1.4.5 (generate and check the Web UI before Cargo) |
| Go | Optional. 1.26.8, only for the historical compatibility tests and fixture tooling that expect a pinned Go. Not needed to build or run `many-ai-cli`; the frozen Go application under `go/` is never built |
| OS | Windows 10/11, macOS, Linux |
| Browser | Chrome / Edge / Firefox / Safari |
| AI CLI | Claude Code, Codex CLI, GitHub Copilot CLI, Cursor Agent CLI, Grok Build CLI, opencode, Command Code (install the providers you intend to use separately) |

### Platform verification

The results below describe earlier versions and do not establish real-environment acceptance of Rust v0.10.0.

- Verified in real environments: Windows local Hub and the Windows unified launcher (`wsl` / SSH tunnel profiles)
- Not yet fully verified in real environments: native Linux, native macOS

Linux/macOS builds are expected to work, but they have not been fully validated in real environments yet. Please use at your own discretion and report any issues.

---

## Quick Download

### Install via a package manager

**Developer install (npm registry — recommended):**

The npm launcher needs Node.js 22 or later. Use a supported Node.js release with current security fixes for it (for example, Node.js 22.23.5 LTS or a later patched release). The package's engine range describes compatibility, not a security support policy. [Node.js security release](https://nodejs.org/en/blog/release/v22.23.5).

```powershell
pnpm add -g many-ai-cli
```

Fallbacks (same registry, pick whichever you already have):

```powershell
bun install -g many-ai-cli
npm install -g many-ai-cli
```

Once installed → next: [Getting started (right after install)](#getting-started-right-after-install). If your shell has not picked up the global bin yet, `pnpm exec many-ai-cli setup` still creates the shortcuts.

> Published to the npm registry since v0.3.0. The package installs your platform's native executable as an optional dependency; the small Node launcher resolves and starts it. Package-manager installation avoids the browser download step (Mark-of-the-Web), though Windows security policies still apply separately (see [Windows first-run & security warnings](#windows-first-run--security-warnings-smartscreen--mark-of-the-web--defender)). If the global command is not found after install, run `pnpm setup` (or reopen your shell) so the global bin directory is on your `PATH`.

**Windows (winget) — one-line paste:**

```powershell
winget install ishizakahiroshi.many-ai-cli; & "$env:LOCALAPPDATA\Microsoft\WinGet\Links\many-ai-cli.exe" setup
```

Once installed → [Getting started](#getting-started-right-after-install).

> Immediately after `winget install`, the current window does not have the new `PATH`, so `setup` is invoked through the winget shim directory with its full path (opening a fresh terminal and running `many-ai-cli setup` works too).
> A new version appears in winget only after its manifest PR is merged into `microsoft/winget-pkgs`, which happens some time after the GitHub Release. If `winget` still shows an older version, use the zip download below.
> On Windows, the package-manager path is preferred when available because it avoids browser-downloaded Mark-of-the-Web. See [Windows first-run & security warnings](#windows-first-run--security-warnings-smartscreen--mark-of-the-web--defender) for signing and policy details.

**macOS (Homebrew) — one-line paste:**

```bash
brew install --cask ishizakahiroshi/tap/many-ai-cli && many-ai-cli setup
```

Once installed → [Getting started](#getting-started-right-after-install).

**Linux — Debian / Ubuntu (.deb) and RHEL-family (.rpm):**

Download the package from [GitHub Releases](https://github.com/ishizakahiroshi/many-ai-cli/releases/latest), together with `SHA256SUMS.txt`, `SHA256SUMS.txt.sig` and `SHA256SUMS.txt.pem` from the same release. The package is installed as root, so verify it first ([Verify Release Artifacts](#verify-release-artifacts-checksum--signature)) and install only if both checks succeed:

```bash
# <version> is the release you downloaded, without the leading "v" (for example 1.2.3)
cosign verify-blob \
  --certificate SHA256SUMS.txt.pem \
  --signature SHA256SUMS.txt.sig \
  --certificate-identity "https://github.com/ishizakahiroshi/many-ai-cli/.github/workflows/release.yml@refs/tags/v<version>" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  SHA256SUMS.txt
sha256sum -c --ignore-missing SHA256SUMS.txt

sudo dpkg -i many-ai-cli-<version>-linux-x64.deb && many-ai-cli setup   # Debian / Ubuntu
sudo rpm -i many-ai-cli-<version>-1.x86_64.rpm && many-ai-cli setup   # RHEL family
```

Once installed → [Getting started](#getting-started-right-after-install).

### Manual download (all platforms)

Get the latest release from [GitHub Releases](https://github.com/ishizakahiroshi/many-ai-cli/releases/latest).

| Platform | Download |
|----------|----------|
| Windows (x64) | `many-ai-cli-<version>-windows-x64.zip` |
| macOS (Intel) | `many-ai-cli-<version>-macos-intel.zip` |
| macOS (Apple Silicon) | `many-ai-cli-<version>-macos-apple-silicon.zip` |
| Linux (x64) | `many-ai-cli-<version>-linux-x64.zip` |

Before extracting, verify the zip against the signed checksums ([Verify Release Artifacts](#verify-release-artifacts-checksum--signature)). Then extract the zip. It contains `many-ai-cli` and `many-ai-cli-launcher`; place them somewhere on your `PATH`.

> Settings and logs are stored in `~/.many-ai-cli/` (created on first run).
> Session logs contain user input and AI output. Treat them as sensitive data.

> **Windows zip users:** After verifying and extracting the zip, run `unblock-windows.cmd` from the extracted folder to clear Mark-of-the-Web (`Zone.Identifier`), then run `many-ai-cli.exe setup` in a terminal (see [Getting started](#getting-started-right-after-install)). For SmartScreen, Defender quarantine, Smart App Control, organization policy, or direct `.exe` launch details, see [Windows first-run & security warnings](#windows-first-run--security-warnings-smartscreen--mark-of-the-web--defender).

### Verify Release Artifacts (Checksum + Signature)

`v0.1.2` and later releases include:

- `SHA256SUMS.txt`
- `SHA256SUMS.txt.sig`
- `SHA256SUMS.txt.pem`

Do this before installing or running anything you downloaded from GitHub Releases (`.deb`, `.rpm` or zip). Package managers (Homebrew, winget) already check the sha256 of the release they install.

1. Verify the signature on `SHA256SUMS.txt`. Name the exact release in the identity, so a signature made for another release does not pass:

```bash
# <version> is the release you downloaded, without the leading "v" (for example 1.2.3)
cosign verify-blob \
  --certificate SHA256SUMS.txt.pem \
  --signature SHA256SUMS.txt.sig \
  --certificate-identity "https://github.com/ishizakahiroshi/many-ai-cli/.github/workflows/release.yml@refs/tags/v<version>" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  SHA256SUMS.txt
```

2. Verify your downloaded files against the checksums (`--ignore-missing` skips the files you did not download; every file you did download must show `OK`):

```bash
sha256sum -c --ignore-missing SHA256SUMS.txt
```

If either step fails, do not install or run the files.

---

## Upgrading to 0.10 (Rust)

v0.10.0 replaces the program inside the release: the executables (`many-ai-cli` and `many-ai-cli-launcher`) are now built from Rust (`rust/`) instead of Go. The command names, the settings file (`~/.many-ai-cli/config.yaml`) and the data folder (`~/.many-ai-cli/`) are the same, so updating keeps your existing settings and your session list (sessions older than the retention period are removed at each start, as in v0.9.0). The text of past conversations is not carried over: v0.10.0 no longer stores conversation text in the history database, and the first start after the update deletes what v0.9.0 saved (see the CHANGELOG). The current public release before it is v0.9.0 (the Go version).

**Update**

1. Choose a moment when no AI work is in progress, then stop the running Hub with `many-ai-cli stop` (or **Exit** on the small Windows taskbar window, which also ends all connected AI sessions). See [Shutdown, zombie protection & Hub crash resilience](#shutdown-zombie-protection--hub-crash-resilience) for what stopping does to running sessions.
2. Copy your data first (see **Back up before updating** below).
3. Install v0.10.0 the same way you installed before; the commands are in [Quick Download](#quick-download). For an npm install, that is `pnpm add -g many-ai-cli@<version>`, as described in [Getting started](#getting-started-right-after-install).
4. On Windows, run `many-ai-cli setup` again from the new version so the shortcuts point at the new executable ([Getting started](#getting-started-right-after-install)).
5. Start the Hub again (the desktop shortcut, or `many-ai-cli serve --open`). A Hub that was left running keeps the old version even after the files are replaced; in that case the dashboard shows a banner saying the Hub is running an OLD build. Run `many-ai-cli stop`, then start it again.

**Back up before updating**

With the Hub stopped, copy the whole `~/.many-ai-cli/` folder (Windows: `%USERPROFILE%\.many-ai-cli\`), subfolders included, to a safe place. Data written by the Rust version may not be readable by v0.9.0, so this copy is what lets you go back. The copy contains your Hub token, the sign-in state of any subscription profiles (`subscriptions/`) and session logs; treat it as sensitive.

**Going back to v0.9.0**

v0.9.0 does not include the security fixes made after it, and it will not get any (see [SECURITY.md](SECURITY.md)). Go back only for as long as you need to.

1. Stop the Hub (`many-ai-cli stop`).
2. Install v0.9.0 again from its [GitHub Releases page](https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.9.0), or through the same package manager at that version (for npm: `pnpm add -g many-ai-cli@0.9.0`).
3. Replace `~/.many-ai-cli/` with the copy you made before updating. Do not leave data that the Rust version has already written next to v0.9.0.
4. Start the Hub again.

### Known limitations

Starting an AI CLI session usually shows its first output in well under a second, but now and then it takes two to four seconds (measured on one machine over 24 launches: median 0.34 s, 95th percentile 0.9 s, slowest 4.0 s). The cause has not been found.

---

## Getting started (right after install)

Whichever install path you used, the next steps are the same.

1. Run this **once**:

   ```
   many-ai-cli setup
   ```

   On **Windows** it creates a single **"MANY-AI-CLI"** shortcut on your desktop and a separate sign-in entry in your **Startup folder**. The desktop shortcut starts or reuses the Hub and opens the browser. The sign-in entry places a small window on the taskbar and does not open a browser. Use **Minimize (−)** to keep the Hub and AI sessions running. **Exit** or **×** ends all connected AI sessions and closes the app; running sessions require confirmation. If you would rather launch it yourself, delete "MANY-AI-CLI" from the Startup folder or switch it off in **Task Manager → Startup apps**. On macOS and Linux it creates **"Many AI Hub Start"** and **"Many AI Hub Stop"** (`.command` / `.desktop`).
2. From now on, just **double-click the desktop shortcut**. On Windows it starts the Hub if needed and opens the browser directly, including the first launch; an existing Hub is reused. **Open browser** on the small taskbar window opens the dashboard again. Use **Minimize (−)** to keep the Hub and AI sessions running. **Exit** or **×** ends all connected AI sessions and closes the app; running sessions require confirmation. On macOS and Linux, "Many AI Hub Start" opens a console window alongside the browser.
3. In the Hub UI, click **"+ New Session"** in the lower left to launch one of the wrapped AI CLIs (claude / codex / copilot / cursor-agent / opencode / grok / command-code). When an approval prompt appears, an action bar shows up under the input — click a button or use the keyboard.

To finish on Windows, use **Exit** or **×** on the small taskbar window. If AI sessions are connected, a confirmation shows their count; choosing **Exit all** ends those sessions, stops the Hub and closes the app. Their conversations stay under **Recent conversations**, so you can continue them the next time you open it. With no connected sessions it exits directly. Closing a browser tab keeps work running until the configured idle timeout. On macOS / Linux, use **"Many AI Hub Stop"** on your desktop. The maintenance command `many-ai-cli stop` stops only the Hub. If you prefer a terminal, `many-ai-cli serve --open` still works — and a Hub that was started in a console window can later be switched to the small taskbar window from **Settings → Hub → Switch to the taskbar window** (Windows), which runs the setup, restarts the Hub and lets active sessions reconnect automatically.

Windows shortcuts retain the executable, home and selected Hub port from setup. If the intended port is not currently running and differs from the saved configuration, use `many-ai-cli setup --port <port>` explicitly. Setup does not copy or migrate existing settings, data or credentials. Minimizing the small window leaves the Hub and sessions running. Its **Exit** button and **×** end all connected AI sessions, stop the Hub and close the app. To replace the executable without stopping the Hub, end that window's process in Task Manager.

For npm updates, install the selected version (for example, `pnpm add -g many-ai-cli@<version>`) and run `many-ai-cli setup` again from that version. Package managers may change the executable's directory between versions, so setup refreshes the shortcuts. Installation does not restart a running Hub; arrange any restart around ongoing AI work. Foreground `serve` and no-argument Hub startup show a logo, version and connection instructions when stdin and stdout are terminals. Background launches and redirected output do not print the authentication URL.

> **Upgrading from an earlier version?** The small taskbar window does not appear just because you installed a newer binary — **run `setup` once** to get the "MANY-AI-CLI" shortcut and the sign-in entry. Doing so **leaves your existing "Start" and "Stop" icons in place** — they keep working. Delete them yourself once you have switched to the small window; `setup` will never remove them for you. An older desktop icon named "Many AI Hub" is the same launcher under the previous name; `setup` replaces it with "MANY-AI-CLI".

> **⚠ About the console window (macOS / Linux)**
> Launching "Many AI Hub Start" opens a console window alongside the browser. **That console *is* the Hub server process** — closing it with `×` terminates the Hub. If it gets in the way, **minimize** it instead of closing it. On Windows the resident process places a small window on the taskbar and starts the Hub detached, so there is no console window to keep open. Use **Minimize (−)** to keep work running. **Exit** or **×** ends all connected AI sessions and closes the app.
> If the Hub goes down unexpectedly or is restarted for maintenance, running AI sessions wait up to **60 minutes** for the Hub to come back before terminating themselves (configurable in `config.yaml` up to 24 hours — extend it for long-running autonomous tasks). A Web UI bug or restart will not silently kill your work. See [Shutdown, zombie protection & Hub crash resilience](#shutdown-zombie-protection--hub-crash-resilience) for details.
> On Linux (GNOME), the first time you use a `.desktop` shortcut on the desktop, right-click it and choose **"Allow Launching"** (this is an OS-level requirement).

### Tip: one skills shelf and one canonical rule file for every wrapped CLI

Once several CLIs are running side by side here, the next annoyance is not `many-ai-cli` itself. Each CLI keeps its skills in its own folder, and each reads a different rule file (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, ...). Writing the same rules once per CLI is where the duplication actually hurts.

You can keep **one** skills shelf and **one** canonical rule file, and let each CLI reach them its own way: symlinks (junctions on Windows) for the shelf, and a one-line pointer for the rules. The guide below walks through it for Claude Code / Codex / OpenCode / GitHub Copilot CLI / Grok / Cursor Agent / Gemini CLI / Antigravity, and the "which CLI actually reads which file" part is **measured, not guessed**.

- The procedure: [docs/manual_shared-skills-and-rules.md](docs/manual_shared-skills-and-rules.md). It is written to be handed straight to an AI agent, stop conditions included.
- A narrative version with diagrams, **in Japanese**: <https://ishizakahiroshi.com/articles/2026/2026-08-30_multi-ai-cli-shared-skills-and-rules/>

The wiring is independent of this tool: it works with or without the Hub. It simply pairs well with running several CLIs at once.

### Tip: give AI browser work its own Chrome profile

When an AI drives the browser through Claude in Chrome, its tabs open in the window of whichever profile the extension is connected to. If that is your everyday profile, AI tabs keep appearing between the Hub and the tabs you are working in, and the more sessions you run side by side, the more they get in the way.

- **Create a separate Chrome profile for AI and connect the extension only there.** AI tabs then stay in that window. Turn the extension off in your everyday profile
- Sign in, inside the AI profile, to the sites you want the AI to operate (where you publish articles, for example). Sites with a large blast radius, such as admin consoles, can go in yet another profile so they cannot be touched by mistake
- The extension is connected only while that profile's Chrome window is open. On Windows you can start a closed profile with `chrome.exe --profile-directory="Profile 2"` (the folder name is the last part of "Profile Path" on `chrome://version`), and the extension reconnects on its own
- The extension must be signed in to the same Claude account as the session. For the limits when you use more than one Claude account, see "Browser integration follows the directory too" under [Multiple subscriptions per provider](#multiple-subscriptions-per-provider)

This is a way of using Chrome, not a many-ai-cli feature.

### Unified launcher (Windows / Linux / macOS)

`many-ai-cli-launcher` (`many-ai-cli-launcher.exe` on Windows) is a unified launcher that manages connection profiles for both WSL and remote server targets. Connection profiles are stored in `~/.many-ai-cli/launcher-profiles.yaml`.

The launcher binary ships for all platforms. `ssh` profiles (`serve` / `tunnel`) work on Windows, Linux, and macOS; `wsl` profiles are Windows-only and report a clear error on other operating systems. On Linux the launcher opens the browser with `xdg-open`, and on macOS with `open`.

#### How it works

The launcher reads your saved profiles and connects to the right Hub — starting one if needed — then opens the browser automatically. Two profile types are supported:

| Type | Use case |
|---|---|
| `wsl` | Start `many-ai-cli serve` inside WSL and open it from the Windows browser (Windows only) |
| `ssh` | Connect to a remote machine (e.g. a remote server or home machine) over SSH (any OS) |

`ssh` profiles additionally support two connection modes:

| Mode | Use case |
|---|---|
| `serve` | SSH into a remote server and start `many-ai-cli serve` on the remote side |
| `tunnel` | Port-forward to a Hub already running on the remote side (kept resident via systemd / tmux / screen) |

In both modes, the Hub continues to bind to `127.0.0.1` only on the remote. The SSH local forward (`-L 127.0.0.1:<port>:127.0.0.1:<port>`) makes it reachable from the Windows browser without exposing the Hub to the network.

A `wsl` profile calls `wsl.exe` internally to start the Linux binary (`many-ai-cli serve`) inside WSL; as soon as the Linux side prints the Hub URL, the Windows default browser opens automatically. The shell is launched with `bash -ilc` (login + interactive), so `~/.bashrc` entries — including `nvm`, `pnpm`, `cargo`, etc. — are fully loaded and in `PATH`. If a port collision is detected on the Windows side (e.g. `many-ai-cli.exe` already holds 47777), the launcher picks the next available port automatically.

#### Setup

The launcher binary is bundled in every release archive next to the main binary (and in the deb/rpm/Homebrew packages). On Windows, download `many-ai-cli-<version>-windows-x64.zip`, extract `many-ai-cli-launcher.exe`, and place it on your `PATH`. On Linux/macOS, extract `many-ai-cli-launcher` from your platform's archive (or install via the package manager) and put it on your `PATH`.

Create `~/.many-ai-cli/launcher-profiles.yaml`:

```yaml
version: 1
profiles:
  # WSL profile — starts the Hub inside WSL
  - name: my-wsl
    type: wsl
    distro: Ubuntu-22.04  # omit to use the default WSL distro
    hub_port: 0           # 0 = auto-select to avoid Windows-side collisions

  # Remote server profile (serve mode) — SSH in and start many-ai-cli serve
  - name: my-remote
    type: ssh
    mode: serve
    host: remote.example.com
    user: your-user
    hub_port: 47777

  # Remote server profile (tunnel mode) — forward to a native Linux Hub (systemd / tmux / screen)
  - name: remote-server
    type: ssh
    mode: tunnel
    host: remote.example.com
    user: your-user
    hub_port: 47777
    token_command: "awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml"
```

#### WSL profile prerequisite: the Linux binary inside WSL

A `wsl` profile requires the Linux `many-ai-cli` binary somewhere on the WSL `PATH`. Download `many-ai-cli-<version>-linux-x64.zip` from the releases page, extract it, and place the binary:

```bash
unzip many-ai-cli-<version>-linux-x64.zip

# Using ~/.local/bin (per-user, no sudo required)
mkdir -p ~/.local/bin
mv many-ai-cli ~/.local/bin/many-ai-cli
chmod +x ~/.local/bin/many-ai-cli

# Verify ~/.local/bin is on PATH
echo $PATH | grep -q "$HOME/.local/bin" && echo "OK" || echo "Add ~/.local/bin to PATH"
```

If `~/.local/bin` is not on your `PATH`, add it to `~/.bashrc`:

```bash
export PATH="$HOME/.local/bin:$PATH"
```

Or, to install system-wide (requires sudo):

```bash
sudo mv many-ai-cli /usr/local/bin/many-ai-cli
sudo chmod +x /usr/local/bin/many-ai-cli
```

Verify inside WSL:

```bash
many-ai-cli --version
```

#### Tunnel mode: end-to-end setup

`tunnel` mode connects to a Hub that keeps running on the remote — closing the launcher window only drops the SSH tunnel, while the Hub and your AI sessions keep running. Reconnect later and pick up exactly where you left off. Here is the full flow from zero.

**A. Remote side (one-time)**

1. Place the Linux `many-ai-cli` binary on the remote machine and make it executable.
2. Start the Linux Hub with a **fixed port** (auto-select is not allowed in tunnel mode) and keep it resident with systemd, tmux or screen:

   ```bash
   many-ai-cli serve --port 47777
   ```

   On first start a random access token is generated and saved to `~/.many-ai-cli/config.yaml` (`token:` key).
3. Decide the command that prints that token — this becomes `token_command` in the profile. Example:

   ```bash
   awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml
   ```

   Run it once over SSH and confirm it prints a single token line.

**B. Windows side (one-time)**

4. Set up SSH **key-based** authentication. The launcher runs `ssh.exe` with `-o BatchMode=yes` (no interactive prompts), so password authentication will not work. Make sure `ssh your-user@host` logs in without a password prompt.
5. Create a profile — either in the launcher UI (Type: SSH / Mode: tunnel) or directly in `launcher-profiles.yaml`:

   | Field | Value | Required |
   |---|---|---|
   | `name` | any name | yes |
   | `type` | `ssh` | yes |
   | `mode` | `tunnel` | yes |
   | `host` | remote IP / hostname | yes |
   | `user` | SSH login user (empty = ssh default) | no |
   | `ssh_port` | non-22 port if needed (0 = default) | no |
   | `identity_file` | empty = default key / agent | no |
   | `hub_port` | the port from step 2 (e.g. `47777`) — must match | yes |
   | `token_command` | the command from step 3 | yes |

**C. Daily use**

1. Start the launcher and pick the profile. It automatically establishes the tunnel, fetches the token via `token_command`, waits for the Hub to respond, and opens the browser.
2. Work in the Hub UI as usual (spawn sessions, approve, etc.).
3. When done, just close the launcher window — only the tunnel drops; remote sessions keep running.
4. Next time, reconnect with the same profile and continue where you left off.

**Common pitfalls**

- **Port mismatch** — the remote `serve --port` and the profile's `hub_port` must be the same number.
- **Password prompt** — BatchMode fails immediately; key authentication is mandatory.
- **Empty `token_command` output** — the Hub must have been started at least once on the remote, otherwise `config.yaml` has no token yet.

#### Launch

```powershell
many-ai-cli-launcher.exe            # open the selection UI
many-ai-cli-launcher.exe --profile my-remote   # connect to a specific profile
many-ai-cli-launcher.exe --last     # reconnect using the last-used profile
many-ai-cli-launcher.exe --ui       # always open the selection UI
```

#### Security

The launcher does not change the Hub's security model:

- The Hub binds to `127.0.0.1` only — no `0.0.0.0` binding, no reverse proxy exposure
- SSH forwarding uses `127.0.0.1`-to-`127.0.0.1` local forward only (no `-g` or `GatewayPorts`)
- Passwords and key passphrases are never saved; key-based authentication is required (`-o BatchMode=yes`)
- The token retrieved by `token_command` is used only for the current session and is not written to `launcher-profiles.yaml`
- The selection UI's list of connections does not carry the token; Open asks the Hub for a one-time launch code at the moment you press it

For the full profile schema, see the `Profile` struct in [rust/src/launcher/profile.rs](rust/src/launcher/profile.rs); the connection flow is in [rust/src/launcher/connector.rs](rust/src/launcher/connector.rs).

#### If Windows blocks the launcher: remote-server access without local `.exe`

If Windows SmartScreen or company policy prevents `many-ai-cli-launcher.exe` from running, users can still connect to a remote-hosted Hub without running any many-ai-cli executable on Windows. This route uses only:

- the Windows built-in OpenSSH client (`ssh.exe`)
- a normal browser
- the Linux `many-ai-cli` binary on the remote server

The tradeoff is that setup is more manual: the user keeps one SSH tunnel window open, then opens the Hub URL in the browser.

**Simpler routes to try first**

1. **Avoid Explorer's SmartScreen dialog via terminal launch (`CreateProcess`)**: use the **Hub 🖥 Server** button (`many-ai-cli serve` → click **🖥 Server** in the header; the Hub holds the SSH/WSL child process so no extra console stays open) or run `many-ai-cli connect --profile <name>` (or `--last`) straight from a terminal.
2. **Clear Mark-of-the-Web or identify the block layer**: run `unblock-windows.cmd` from the extracted folder — see [Windows first-run & security warnings](#windows-first-run--security-warnings-smartscreen--mark-of-the-web--defender) for the difference between Mark-of-the-Web, SmartScreen, Defender quarantine, and Smart App Control.
3. **If no local `.exe` can run at all**, use the manual SSH-only steps below.

**What is saved where**

| Item | Saved on | Notes |
|---|---|---|
| SSH host, user, key path | Windows `%USERPROFILE%\.ssh\config` | Safe to keep locally; this is normal SSH configuration |
| Hub token | Remote server `~/.many-ai-cli/config.yaml` | Do not paste it into public chats, issues, or screenshots |
| Hub preferences, favorites, spawn defaults | Remote server `~/.many-ai-cli/config.yaml` | Persist across reconnects because the Hub runs on the remote server |
| Logs and attachments | Remote server `~/.many-ai-cli/logs/`, `~/.many-ai-cli/attachments/` | They are not stored on the Windows PC |
| Working repositories | Remote server filesystem | The Hub edits the remote server's files, not files on the Windows PC |

**A. Choose and prepare the remote server**

Use any provider that gives you a Linux VM with SSH access. A small Ubuntu 22.04/24.04 machine is enough to start; 1 GB RAM is a practical minimum, and 2 GB+ is more comfortable once provider CLIs and long sessions are running. Free tiers can work, but check whether they sleep, reset disks, or block long-lived SSH connections.

Keep the firewall/security group simple:

- allow SSH only (`22/tcp`, or your custom SSH port)
- do **not** open `47777`, `47877`, or any Hub port to the internet
- do **not** put the Hub behind nginx, Caddy, Cloudflare Tunnel, or a public reverse proxy

Install the Linux `many-ai-cli` binary on the remote server. One common per-user layout is:

```bash
mkdir -p ~/.local/bin
# Download and unzip many-ai-cli-<version>-linux-x64.zip from GitHub Releases.
mv many-ai-cli ~/.local/bin/many-ai-cli
chmod +x ~/.local/bin/many-ai-cli
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc
many-ai-cli --version
```

Also install and sign in to the provider CLIs you plan to use (`claude`, `codex`, `copilot`, `cursor-agent`, `grok`) on the remote server, because sessions run there.

**B. Start the Hub on a fixed loopback port**

For a first test, run it in a normal SSH shell:

```bash
mkdir -p ~/work
cd ~/work
many-ai-cli serve --port 47777
```

For daily use, keep the Linux Hub resident with `tmux`, `screen` or `systemd`. The simplest manual option is `tmux`:

```bash
tmux new -s many-ai-cli
cd ~/work
many-ai-cli serve --port 47777
```

Detach from tmux with `Ctrl+B`, then `D`. Later, reattach with:

```bash
tmux attach -t many-ai-cli
```

Confirm the Hub is listening only on loopback:

```bash
ss -ltnp | grep ':47777'
```

Expected: `127.0.0.1:47777`. If you see `0.0.0.0:47777` or the remote server's public IP, stop and fix the setup before connecting.

Get the token:

```bash
awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml
```

**C. Save the SSH connection on Windows**

Create or edit `%USERPROFILE%\.ssh\config`:

```sshconfig
Host remote-host
  HostName remote.example.com
  User ubuntu
  Port 22
  IdentityFile ~/.ssh/id_ed25519
  ServerAliveInterval 30
```

Test it from PowerShell:

```powershell
ssh remote-host
```

If SSH asks for a password every time, set up key authentication first. The tunnel can be kept open with password auth, but key auth is much less error-prone.

**D. Open the tunnel**

In a Windows PowerShell window, run:

```powershell
ssh -N -T `
  -o ExitOnForwardFailure=yes `
  -o ServerAliveInterval=30 `
  -L 127.0.0.1:47777:127.0.0.1:47777 `
  remote-host
```

Keep that window open. It is the private cable between your browser and the remote server's Hub.

Now open this in the Windows browser:

```text
http://127.0.0.1:47777/?token=<token-from-the-remote-server>
```

Do not replace `127.0.0.1` with the remote server's IP address. The browser should always connect to the local forwarded port.

**Optional: a local `.cmd` tunnel shortcut**

Users who do not want to remember the SSH command can create a local file such as `connect-many-ai-cli.cmd`. This file does not contain the token; it fetches the token over SSH each time and opens the browser after starting the tunnel.

```batch
@echo off
set HOST=remote-host
set PORT=47777

for /f "tokens=2" %%T in ('ssh %HOST% "cat ~/.many-ai-cli/config.yaml" ^| findstr /b token:') do set TOKEN=%%T
if "%TOKEN%"=="" (
  echo Failed to read Hub token from %HOST%.
  pause
  exit /b 1
)

start "many-ai-cli tunnel" ssh -N -T -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -L 127.0.0.1:%PORT%:127.0.0.1:%PORT% %HOST%
timeout /t 2 >nul
start "" "http://127.0.0.1:%PORT%/?token=%TOKEN%"
```

Close the `many-ai-cli tunnel` window to disconnect. The remote Hub and any remote sessions continue if you started the Hub with `tmux`, `screen` or `systemd`.

**Common no-launcher pitfalls**

- **Browser shows 403/404/blank** - the token is wrong or the remote Hub was restarted; fetch the token again from the remote server.
- **Terminal area does not connect** - local and remote ports must match exactly: `47777:127.0.0.1:47777`.
- **`ssh: bind: Address already in use`** - another local process is using the port; choose a different fixed port on both the remote server's Hub and the SSH tunnel.
- **Files are "missing"** - the Hub runs on the remote server, so it sees the remote server's files only. Clone or mount the repository on the remote server.
- **Free-tier server disconnected** - reconnect SSH and, if needed, reattach/restart the tmux/screen/systemd Hub.

---

## Using from a smartphone (iPhone / Android)

> **Note (beta / draft)** — The smartphone UI is a preview in v0.3.x. Layout, interactions, and notification behavior may change in future releases. Please share feedback via GitHub Issues.

The Hub UI is mobile-ready (responsive layout, touch-sized buttons, a mobile key panel for Esc/Ctrl/arrows, and PWA support). Phone home and the session list show real running minutes, and search filters both live sessions and recent conversations. Because the Hub binds to `127.0.0.1` only, a phone cannot reach it over Wi-Fi by opening the PC's LAN IP — and that is by design. Instead, the phone uses the same pattern as remote PC access: **an SSH local forward that points the phone's own `127.0.0.1` at the Hub.** No public exposure is required (and none is supported).

**What you need on the phone**

- An SSH client app that supports local port forwarding (e.g. [Termius](https://termius.com/) — the free plan is enough)
- A normal browser (Safari / Chrome)

### A. Home PC on the same Wi-Fi

1. Enable an SSH server on the PC that runs the Hub
   - Windows: Settings → System → Optional features → add **OpenSSH Server**, then start the `sshd` service
   - macOS: System Settings → General → Sharing → **Remote Login**
   - Linux: install/enable `sshd`
2. In Termius, register the PC as a host (its LAN IP, e.g. `192.168.x.x`, with your PC user; key auth recommended)
3. Add a **Port Forwarding** rule: type **Local**, phone side `127.0.0.1:47777` → destination `127.0.0.1:47777`
4. Connect the tunnel, then open `http://127.0.0.1:47777/?token=<token>` in the phone browser (the token comes from the PC's `serve` output or `~/.many-ai-cli/config.yaml`)
5. Share menu → **Add to Home Screen** to install it as a PWA — from then on it launches like an app

### B. Remote server

Identical to A, with the remote server as the Termius host. If you also use a home PC Hub, give each destination its own phone-side port (next section).

### Port allocation for multiple Hubs

A tunnel occupies the phone-side listen port, and on a PC that runs its own Hub, local port `47777` is already taken — so assign one fixed phone-side port per destination:

| Destination | Phone-side URL | Termius local forward |
|---|---|---|
| Home PC | `http://127.0.0.1:47777/?token=<PC token>` | `47777` → `127.0.0.1:47777` |
| Remote | `http://127.0.0.1:47778/?token=<remote token>` | `47778` → remote `127.0.0.1:47777` |

The Hub itself stays on `47777` everywhere; only the phone-side listen port differs. Do **not** reuse one phone-side port for two Hubs: browsers treat the port as part of the origin, so reusing it would make two different Hubs share one PWA install, service worker, cache, and `localStorage` — and token mismatches after switching tunnels. Separate ports give you two independent home-screen icons ("Home" / "Remote") that never interfere.

### Mobile usage notes

#### Shared instructions and routines

The **CLI / Chat** tabs select how to read the same session. Chat hides classified
thinking and folds progress records; CLI shows the terminal. The choice is kept
in the browser separately for desktop and mobile. Switching views keeps your
reading position and does not start another AI session.

Use the prompt-template button beside the input to reuse the same saved
instructions on a PC or phone connected to the **same Hub**. The list refreshes
when reopened or when the page regains focus. Unsaved edits stay local; if another
device changes the list, choose explicitly which version to keep.

Open **Routines** from the sidebar or mobile home. Save an instruction, project
directory and provider, then review it before **Run now**. A routine uses a new
session with the existing permission settings. Its history keeps the instruction
used for that run and any received result; enabled completion notifications open
that exact run again. “Finished” means an end signal arrived, not that every part
of the requested work succeeded. When no result is available, open the session
to inspect it. Saved result text is limited to 256 KiB per run. For Claude Code and Codex the
end signal comes from the CLI's transcript, not from text in the terminal. After
`/clear`, `/new` or `/resume` in Claude Code, a signal in the terminal counts too
until the Hub learns the new transcript: at once with Claude Code's status line
on, otherwise for the rest of that conversation.

Daily and weekday schedules use the selected time zone and require the Hub and
host to stay running. Missed schedules are skipped, and an active run prevents
another overlapping run of the same routine. An offline phone cannot start a
routine; reconnect and retry the action. Push still requires the existing opt-in
and a supported browser. Routines are shared within one Hub, not across separate
Hub installations. Time zone rules come from the IANA database bundled with the
Hub (2026f), the same on every OS, and a zone is named exactly as listed there
(for example `Asia/Tokyo`).

#### Connectivity

- **iOS suspends background apps**, so the tunnel drops when Termius is backgrounded for a while. Sessions keep running on the host; reopening Termius reconnects, and the PWA picks up where it left off.
- **Web Push** (if enabled in Settings and subscribed) can still deliver notifications while the tunnel is down — but opening the Hub from a notification requires the tunnel to be reconnected first.
- The token is saved in `config.yaml` and stays the same across Hub restarts until you change or remove `token:`; if the browser shows 403, fetch the current token again.

### Receiving approval notifications without the tunnel (ntfy / webhook)

Web Push requires a live browser subscription, which drops with the tunnel. **ntfy** is an outbound HTTP push service — the Hub POSTs to the ntfy server, and the ntfy app on your phone receives it. No persistent tunnel needed.

**Setup (ntfy — recommended for simplest experience)**

1. Install the [ntfy app](https://ntfy.sh/) on your phone (iOS / Android, free)
2. In the Hub Settings panel → **ntfy / webhook notification** → click **Configure...**
3. Click **+ Add ntfy**; leave the URL as `https://ntfy.sh` (or enter your self-hosted URL)
4. Click **Generate** next to Topic to create a random private topic name, then click **Save**
5. In the ntfy app, subscribe to the same topic (`anyaicli-xxxx`)
6. Click **Send test** to verify the phone receives the notification
7. Tick **Approval** under Events (default) so the Hub sends a notification on every approval prompt

The Hub token is **never included** in the ntfy payload. The topic name itself is the only shared secret — use a long random string (the Generate button produces one).

With the **Approval** event, a notification carries one-tap **Approve** and **Reject** buttons. Their links answer that prompt without the Hub token or PIN for 120 seconds, so anyone who reads the notification in that time can use them (high-risk prompts get no Approve button). The buttons are attached only when the ntfy server URL is `https`; with an `http` server the notification carries only **Open**. Notifications do not follow redirects.

**Setup (generic webhook)**

Click **+ Add webhook** and enter any URL that accepts a `POST` request with JSON body `{"title":"...", "body":"..."}`. Examples: Discord webhooks, Slack incoming webhooks, custom relay servers.

---

## Launching from a terminal (advanced)

If you prefer driving things from a shell — for scripting, shell integration, or muscle memory — these options are equivalent to clicking "+ New Session" in the UI. Use whichever you like.

### Option A: provider as a subcommand

```bash
many-ai-cli claude      # auto-starts Hub in the background if not running, then launches Claude
many-ai-cli codex       # same
many-ai-cli copilot     # same, using the installed GitHub Copilot CLI
many-ai-cli cursor-agent # same, using the installed Cursor Agent CLI
many-ai-cli grok        # same, using the installed Grok Build CLI
many-ai-cli opencode    # same, using the installed opencode
many-ai-cli command-code # same, using the installed Command Code
```

You do not need to run `many-ai-cli serve` first.

### Option B: `wrap` subcommand (for debugging)

```bash
many-ai-cli wrap claude
many-ai-cli wrap codex
many-ai-cli wrap copilot
many-ai-cli wrap cursor-agent
many-ai-cli wrap grok
```

Functionally identical to Option A; useful when you want to be explicit about the wrapper layer.

### Option C: transparent mode (`MANY_AI_CLI_AUTO`)

Initialize the shell once, then your normal `claude` / `codex` / `copilot` / `cursor-agent` / `grok` commands transparently go through the wrapper.

> `many-ai-cli shell-init` emits **POSIX shell (bash / zsh) only** function definitions. There is no PowerShell snippet — see below for a manual alternative.

```bash
# Run once per shell startup (bash / zsh)
eval "$(many-ai-cli shell-init)"

# Turn on per-session — only the shells where you opt in are wrapped
export MANY_AI_CLI_AUTO=1
claude    # → goes through the wrapper, auto-starts Hub if needed
codex     # → same
copilot   # → same
cursor-agent # → same
grok      # → same
```

Without `MANY_AI_CLI_AUTO=1`, `claude` / `codex` / `copilot` / `cursor-agent` / `grok` behave exactly as the original commands. No global `.bashrc` modification.

GitHub Copilot support only wraps the official installed CLI in a PTY. `many-ai-cli` does not read, store, or proxy GitHub OAuth tokens, PATs, or Copilot credentials.

Cursor Agent support only wraps the official installed `cursor-agent` CLI in a PTY (it assumes you are already signed in). `many-ai-cli` does not read, store, or proxy Cursor session tokens or credentials.

Grok support only wraps the official installed `grok` CLI (xAI's Grok Build CLI) in a PTY (it assumes you are already signed in via your grok.com login, which requires a SuperGrok or X Premium+ subscription). `many-ai-cli` does not read, store, or proxy xAI session tokens or credentials.

#### OS-specific automation examples

**PowerShell (Windows)**

Add the following to your `$PROFILE` (since `shell-init` does not support PowerShell, the functions are defined directly):

```powershell
if ($env:MANY_AI_CLI_AUTO -eq '1') {
    function claude { many-ai-cli claude @args }
    function codex  { many-ai-cli codex  @args }
    function copilot { many-ai-cli copilot @args }
    function cursor-agent { many-ai-cli cursor-agent @args }
    function grok { many-ai-cli grok @args }
}
```

Set `MANY_AI_CLI_AUTO=1` on a specific Windows Terminal profile to enable transparent mode only in that tab:

```jsonc
{
  "name": "AI Watch",
  "commandline": "pwsh.exe -NoExit",
  "environment": { "MANY_AI_CLI_AUTO": "1" }
}
```

**iTerm2 (macOS)**

- Profiles → Environment → Variables: `MANY_AI_CLI_AUTO=1`
- Profiles → General → Send text at start: `eval "$(many-ai-cli shell-init)"`

**tmux (all OSes)**

```bash
# ~/.tmux.conf
set-option -g default-command "MANY_AI_CLI_AUTO=1 bash -c 'eval \"$(many-ai-cli shell-init)\"; exec bash'"
```

---

## Subcommands

| Command | Description |
|---|---|
| `serve [--open] [--port N]` | Start the Hub. `--open` opens the browser automatically |
| `connect --profile <name> \| --last` | Connect to a remote Hub from the terminal using a saved launcher profile (SmartScreen-safe alternative to the launcher `.exe`) |
| `claude [args...]` | Launch Claude Code through the Hub |
| `codex [args...]` | Launch Codex CLI through the Hub |
| `copilot [args...]` | Launch GitHub Copilot CLI through the Hub |
| `cursor-agent [args...]` | Launch Cursor Agent CLI through the Hub |
| `grok [args...]` | Launch Grok Build CLI through the Hub |
| `opencode [args...]` | Launch opencode through the Hub |
| `command-code [args...]` | Launch Command Code through the Hub |
| `provider add \| list \| remove \| test` | Register, list, remove and test-run an AI CLI (see [Custom providers](#custom-providers-power-users)) |
| `wrap <provider> [args...]` | Wrap an arbitrary provider (for debugging) |
| `shell-init` | Emit shell function snippets for transparent mode |
| `status` | Show whether the Hub is running |
| `stop` | Stop the Hub |
| `log-clean <session.jsonl>` | Generate a clean transcript from session history |
| `uninstall [--purge]` | Remove settings and logs and uninstall; `--purge` also removes the binary itself |

---

## Hub UI

Open `http://127.0.0.1:47777/?token=<token>` in your browser.

![many-ai-cli dashboard](assets/readme-dashboard.png)

```
┌─ MANY-AI-CLI  [1][0][6] │ ● Claude:2  ● Codex:5         [Settings] ─┐
├──────────────────────────┬──────────────────────────────────────────────┤
│ [+ New Session]          │ ● Codex  cwd: C:\src\many-ai-cli  [↑ to top] │
│ 📁 many-ai-cli  [1][0][6] │ Terminal output — Windows PowerShell         │
│ ─────────────────────── │                                              │
│ 📌 #7 ● Codex Running × │   (xterm.js terminal output)                │
│    Last: 00:11:57       │                                              │
│    docs/local/plan_…    │                                              │
│                         │                                              │
│ #6 ● Codex   Standby × │                                              │
│    Last: 00:05:48       │   ┌─ Approval (only when waiting) ──────┐    │
│    docs/local/plan_…    │   │ Command: npm install axios          │    │
│                         │   │ Risk: MEDIUM                        │    │
│ #4 ● Claude  Standby × │   │ [YES (y)] [NO (n)]                  │    │
│    Last: 23:00:38       │   └─────────────────────────────────────┘    │
│    Mostly local exec…   │ ─────────────────────────────────────────── │
│                         │ [📎] Input  auto mode on (shift+tab)        │
│   …(rest omitted)…      │      [Send] [🪄] [/clear] [/model] [/]      │
└──────────────────────────┴──────────────────────────────────────────────┘
  Header chips [1][0][6] = "running / waiting / standby" session counts
```

### Layout

- **Header** (narrow or touch layouts, and detached windows)
  - Status summary chips `[running][waiting][standby]` (the waiting chip blinks when > 0) and per-provider connection counts such as `Claude:N / Codex:N / Copilot:N / Cursor Agent:N / Grok:N`. On a wide, mouse-driven screen there is no header strip: the logo and action buttons sit in the top row of the sidebar, and these chips sit beside the Settings button.
- **Left sidebar (session list)**
  - Top: the card-outline-plus button opens the existing New Session dialog. The provider list ends with **Add AI CLI**, which opens the same dialog as **Settings → AI CLI integrations**.
  - **Saved settings**: fill in the New Session dialog (AI, folder, model, subscription, approval mode, first instruction and so on), press **☆ Save settings** at the bottom and give them a name. They then appear under **Saved settings** at the top of the AI list. Choosing one fills in the fields, and you press **Launch** after a look (choosing alone starts nothing). Remove one with `×` or the Delete key. With none saved, the list shows only the AIs. If something you saved is not available now, such as a removed subscription, the dialog says so. Up to 20 are kept; saving more drops the one at the bottom.
  - **Session-list tabs** group multiple cards. First use starts with one localized **Tab 1** containing existing sessions; the tab-outline-plus button adds an empty tab. Switching a list tab leaves the active conversation and panes unchanged. Right-click, long-press, or press Shift+F10 on a tab to rename, delete, or move it left/right; arrow keys, Home and End navigate the strip. Drag tabs to reorder, drag a card onto a tab, or drag a project heading onto a tab to move that project's roots in the selected tab (children included). The card menu also offers a destination chooser. A root session and its children move together; moves wait if an ancestor is missing during reconnect. Deleting a populated tab asks where to move its sessions and never stops processes or removes history. The last tab cannot be deleted.
  - Tab names, order, lifecycle-aware memberships, selected tab and scroll offsets are saved in this browser for this Hub origin, separately from synchronized preferences. Inactive tabs show live waiting/approval counts. The toolbar and strip stay visible while the cards scroll. On the Rust Hub, user-spawned sessions use the tab captured at the launch click, including through confirmation dialogs. Assignment requires trusted request correlation plus the actual session ID, start time and Hub instance. Grid windows use only those confirmed sessions; external/unconfirmed sessions remain discoverable in the default tab. Children inherit their real root, a deleted destination falls back to the default tab, and reconnect never reverses a manual move. Pending correlation is session-local, retained for up to 30 minutes and bounded to 128 requests; lost HTTP responses and partial grid failures do not discard accepted starts. Older Hubs without correlation retain default-tab visibility without guessed assignment or grid selection. See the [correlation contract](docs/bot/session-list-tabs/SPAWN-CORRELATION.md) for compatibility and cleanup limits. Final review and product/Windows acceptance remain separate for this draft.
  - Sessions are grouped by **project folder** (the directory where the wrapper was launched). Each group shows its own session-count chips and a Files entry.
  - Each session card: `×` (close; a running session asks before the AI is stopped, a stopped card does not) / provider-colored dot + ID + state badge (Running / Standby / Pending / Error / Disconnected) / branch badge when Git is available / one-line preview of recent output.
  - Right-click a card to open the Git view, open the Files tab, activate the session, or copy the session ID.
  - Errored sessions stay in the list until you click `×`.
  - **Recent conversations**: conversations that were closed or stopped — closed with `×`, closed with many-ai-cli, cut off when the Hub stopped unexpectedly, or ended on their own — are all kept, newest first, under the **🕘 tab** in the session list's tab column. Each card shows the first request (as its title), the folder and time, one line of the last exchange, and the tab it was in. **Clicking a card switches to that tab and continues the conversation** in the same folder, where it left off, without sending anything. To open it in another tab, drag the card onto that tab (a conversation with no recorded tab opens in the work tab you used last). Claude Code, Codex CLI, Antigravity, OpenCode, Grok Build, GitHub Copilot CLI and Cursor Agent can continue this way; when it is not clear which conversation a card belongs to, you are asked to choose instead of one being picked for you. A card that cannot continue shows the earlier conversation and offers **Start from a summary**. A card started with approvals skipped shows an **Approvals skipped** badge and asks again before it starts. Change the number next to the heading (20 at first) to reach older conversations, type a name or repository to filter (`*` and `?` work), and press 📌 to keep a conversation at the top. Conversations known to contain only commands such as `/model` are left out.
  - Fixed footer at the bottom: `Settings`. It opens the existing General settings each time. Choose `Usage` or `Hub` in the settings navigation for provider usage or Hub actions (external access, mobile QR and bug report). Other settings remain in the same navigation (General / Connections & plans / Input / Approvals & notifications / Maintenance). A search box at the top left narrows the items; close it with the `Close` button or Esc.
- **Right pane (terminal + input)**
  - Top bar: active session's provider and cwd, plus `↑ to top` to scroll the PTY buffer back to the start.
  - Center: PTY output rendered live with xterm.js.
  - Bottom: multi-line input box, attach / send buttons, slash-command picker (`/clear`, `/model`, `/`), and the auto-mode toggle hint `shift+tab`.
- **Tabs**: Terminal, Chat, Multi, Files, Git, and Review tabs share the main area. Files, Git, and Review tabs are loaded lazily and can be restored after restart.
- **Chat**: chat view extracts user turns, AI output, approvals, and attachments from the live PTY stream. To keep it beside the terminal, place a Chat pane next to a Terminal pane in Multi.
- **Multi tab**: shows several sessions in a grid and routes focus, input, resize, and approval UI to the active pane.
- **Approval action bar**: appears above the input when an approval is pending. Single prompts use buttons; multi-question prompts render stacked choices with "Submit all".
- **Fold the action bar**: `✕` folds the action bar into a one-line strip just above the input; click the strip to open it again. While it is folded, your keys go to the terminal, and the approval stays pending. The one exception is an empty Enter (or the send button with an empty input) while a high-risk approval is folded: it is not sent, and a toast asks you to open the strip.
- **Files tab**: left tree + right preview for project files. Markdown/code can be previewed, paths can be copied, and file move/rename actions are available from the context menu. Clicking the tab while viewing a terminal opens Files as a split pane beside the CLI (drag the border to resize, close the pane to go back); a file chosen there opens in a centered preview modal that can be popped out to its own window.
- **Git tab**: read-only commit log, ref selector, commit detail, changed files, diff preview, copy actions, and a guarded Commit all modal for local commits.
- **Review tab**: per-file diff of the working tree or a single AI turn, with the same Commit all / push actions as the Git tab. Also reachable from the Files tab's + menu and from a chat turn's "Review" link — all three open the same tab. Shows a plain message instead of a diff when the session's folder is not a git repository.
- **Sync with terminal input**: if you resolve the prompt by typing `y` / `n` directly in the terminal, the action bar disappears automatically.
- **File and image attach**: paste or drag-and-drop into the attach area; the file is materialized locally and a path reference is injected into the PTY on send.
- **Settings → Display density**: Standard keeps the two-line sidebar cards; Compact uses one-line cards and thinner project headings, with details after a short hover. This choice is saved only in the current browser.
- **Status bar (bottom)**: a single line at the bottom of the right pane showing the active session's tokens, cost, context usage, and more. On phones it stays hidden, except for a one-line warning above the input when context, compaction or the rate limit is near its limit. See [Status bar (bottom)](#status-bar-bottom) below (toggle visibility from the settings panel).

### Usage notes

- **Approval**: When an AI CLI requires approval, an action bar appears above the input. Click the button or navigate with `←` / `→` and confirm with `Enter`. For multi-question approvals, select each section and submit them together.
- **Chat / Multi**: Use the unified tab bar to switch from the terminal to conversation history, or to a multi-pane grid where terminals, chats and other views sit side by side.
- **Files**: Click the project group's Files entry or right-click a session card → Open Files Tab. Preview files in the right pane and use the context menu for copy/open/move/rename actions.
- **Git**: Click a branch badge or press `Ctrl+Shift+G` to open the Git view for the current session. Commit all stages the whole working tree with `git add -A`, then runs `git commit` only after Review.
- **Terminal input**: Type directly in the input field and press `Enter` to send. Use `Shift+Enter` for a newline. Esc while the input still has text keeps that draft.
- **File and image attach**: Paste (`Ctrl+V`) or drag-and-drop a file onto the attach area to inject a local file path reference into the session.
- **Voice input**: Click the 🎤 button or press `Alt+V` to start/stop voice input. See the [Voice Input](#voice-input) section for engine selection and details.
- **Spawn**: Click **+ New Session** to start a new AI CLI session from the browser.

  With **Run this session in a dedicated git worktree** ticked, the session works in `<repo>/.git-worktrees/` on a `many-ai/…` branch; with `user_prefs.spawn.worktree_cleanup: delete`, closing it removes that worktree (never the branch) when nothing is left uncommitted and the branch is merged into the local HEAD or into the upstream of the repository's current branch as it was last fetched, and one still unmerged at close is checked again each time the Hub starts. The Hub does not fetch on its own: after a merge on the remote, fetch (the Git view, or your own Git) and the worktree is removed at the next check. A squash or rebase merge on GitHub creates new commits, so it is not recognized as merged and the worktree stays.
- **AI launch shell (Windows)**: In **Settings → Session → AI launch shell**, choose **Standard (automatic)** to keep the existing direct-launch and `.cmd` compatibility behavior, **PowerShell 7 (`pwsh`)** to load normal profiles before starting the selected CLI, or **Command Prompt (`cmd`)** to start it through `cmd`. This applies to new interactive AI sessions.

  It does not affect existing sessions, plain Shell or headless sessions, update/maintenance commands, Usage checks, login helpers, or commands an AI runs itself; no performance improvement is guaranteed. If the saved choice is unavailable or unsupported, the UI shows why and launch fails instead of falling back. Explicit modes can also reject an unresolved `.cmd` shim if its path contains spaces or any argument is empty, contains spaces, ends in `\`, or contains `cmd` metacharacters; use **Standard (automatic)** or a native executable in those cases.

### Status bar (bottom)

A single line at the bottom of the right pane, under the Paste / drop row, shows the status of one active session (toggle visibility from the settings panel). It does not extend under the sidebar. Segments are laid out left to right; any segment whose data is unavailable is hidden automatically.

On phones (720px or narrower) the line stays hidden by default. Only when context usage (90% or more), compaction, or the rate limit (90% or more) is near its limit does a one-line warning appear above the input; tapping it opens the details.

```
"got it…" │ 📁 many-ai-cli ⎇ develop │ tok ↑63.7k ↓1.1k │ ⛁ 100% │ $0.8134 · today $12.3460 │ ~$5.4/h │ ⏱ 8m 58s │ 🟢 │ ▶1 ⏸6
```

- **Number, state, provider and model, effort** — on desktop these sit at the left end of the unified tab bar at the top of the right pane, so this line leaves them out (they still appear in the details opened from the "…" button)
- **Work label** — a summary of the latest user input or AI output (dimmed)
- **📁project ⎇branch ±git** — project folder name, Git branch, and number of changed files
- **ctx** — context-window usage gauge. **It goes green → amber (80%) → red (90%); red is a danger signal that the window is nearly full.** Click to copy `used/limit` (shown only when the model's limit is known)
- **tok ↑in ↓out** — input / output token counts. Click to copy the values
- **⛁** — prompt-cache hit rate. Higher is more cost-efficient (high is good, informational only)
- **Cost** — estimated cost for the current session plus today's total (`· today …`). Click to open a per-session breakdown popover. Shows `$ —` when cost is unknown
- **burn** — burn rate (`$/h` or `tok/min`), shown after the first 10 seconds
- **⏱ elapsed** — session elapsed time; while running, `▷` also shows the current turn's elapsed time
- **Connection** — WebSocket state to the Hub (🟢 open / 🟡 connecting / 🔴 closed)
- **Fleet badge** — totals across all sessions (▶ running / ⏸ standby / ⚠ waiting). Click ⚠ to jump to a session awaiting approval

> Token- and cost-related segments (ctx / tok / ⛁ / cost / burn) appear only for Claude / Codex sessions. Codex does not expose exact billing totals through the CLI, so many-ai-cli reads rollout token_count data after the Stop hook and calculates an estimate from its local pricing table and model context limits.

---

## Keyboard Shortcuts

| Key | Action |
|-----|--------|
| `Enter` | Send message |
| `Shift+Enter` | New line in input |
| `Tab` / `Shift+Tab` | Switch to next / previous session |
| `←` / `→` | Move focus between action bar buttons (when action bar is visible and input is empty) |
| `Enter` | Click focused action bar button |
| `Alt+V` | Toggle voice input on/off |
| `Ctrl+Shift+G` | Open the Git tab for the current session |
| `Ctrl+Shift+F` | Open the Files tab for the current session |
| `Ctrl+V` | Paste image into attach area |
| `Ctrl+C` | Send SIGINT to PTY (or copy selected text) |
| `Ctrl+D` | Send EOF to PTY |
| `Ctrl+O` | Expand Claude Code folded content |
| `Ctrl+K` | Open the command palette (run commands, cross-session search) |
| `Alt+1..9` | Switch to the matching numbered session |
| `?` | Open the keyboard shortcut list |

---

## Voice Input

You can dictate text into the Hub UI input box.

### Choosing an engine

- **Browser** — Chrome / Edge Web Speech API. **Audio is sent to Google / Microsoft recognition servers.** Fast and accurate; pick this when convenience and accuracy matter more than privacy.
- **Smartphone usage** — instead of the Hub's voice engines, you can use the **phone OS's voice input or an IME** (on iPhone, third-party IMEs like `Gboard` are an option too). These are also cloud-based like the Browser engine, but the phone IME path is often more responsive on mobile.

In short: "want convenience and accuracy → Browser or phone IME". If you do not want audio leaving the machine, turn voice input `OFF` and type instead.

### How to use

1. In Settings → Voice, choose a recognition engine (`OFF` / `Browser`)
2. Click the 🎤 button or press `Alt+V` (macOS: `Option+V`) to start recording
3. Speak into the microphone
4. Recognized text is inserted into the input box as you speak
5. Review the input box and press `Enter` to send

> **Browser**: Chrome / Edge (Web Speech API)
> Microphone permission is required on first use.

> ⚠️ **Privacy note**: In Browser mode, recorded audio is sent to the browser vendor's speech-recognition servers (Google / Microsoft). The Hub does not receive the audio. See "Security / Privacy → Outbound network traffic".

### Auto-submit trigger

In Settings → Auto-submit trigger, turn on the toggle and set a submit phrase. When the phrase is detected at the end of voice recognition or typed input, the message is sent automatically.

**Example**: with the phrase set to `send`
- Saying "fix the bug **send**" → "fix the bug" is sent automatically
- Typing `fix the bug send` → "fix the bug" is sent automatically

The phrase itself is not sent to the PTY or the AI.

### End-of-speech wait time

In Settings → Voice you can change the "end-of-speech wait time". This applies to Browser recognition only. Even after Chrome's recognition auto-stops on silence, it resumes recognition if you speak again within the configured number of seconds.

### Troubleshooting

If Browser recognition stops responding (button press has no effect, or the microphone picks up audio but no text appears):

1. **Fully restart Chrome** (close all windows and relaunch). Chrome's internal Speech Recognition state can get stuck and a full restart clears it — this is the most common fix.
2. If that doesn't help, paste `chrome://settings/content/all?searchSubpage=127.0.0.1` into the address bar, reset the microphone permission for `127.0.0.1`, and allow it again.
3. If it still fails, delete all site data for `127.0.0.1` from the same page.

> If voice input works in Incognito with the same Hub URL, the issue is in your normal Chrome profile's internal state. The steps above will recover it.

Use **Settings → Voice → Diagnose** to identify the problem and copy a diagnostic log.


---

## Settings

The config file is auto-created on first run.

| OS | Path |
|---|---|
| Windows | `%USERPROFILE%\.many-ai-cli\config.yaml` |
| macOS / Linux | `~/.many-ai-cli/config.yaml` |

```yaml
hub:
  port: 47777               # default port (auto-probes 47778, 47779... on collision)
  auto_shutdown: true       # true = a wrapper that loses its Hub connection ends its CLI; false = it waits to reattach while the Hub is unreachable
  log_dir: ""               # empty = ~/.many-ai-cli/logs
  idle_timeout_min: 60      # minutes before idle sessions are auto-disconnected (0 = disabled)
  wrapper_reconnect_grace_sec: 3600  # how long wrapped sessions wait for a crashed/restarted Hub (0–86400)
  terminal_color: force     # force / inherit / off — colors in terminal panes. Also editable in Settings.

ollama:
  base_url: ""              # empty = http://localhost:11434. For another host, use e.g. http://<host-ip>:11434


log:                        # hub.log rotation (size-based)
  enabled: true
  max_size_mb: 10           # max size per file
  max_backups: 3            # number of rotated files to keep
  compress: false           # gzip rotated files

token: ""                   # empty = randomly generated on startup (URL stays stable across restarts)
```

To reset the `token`, delete the `token:` line and restart the Hub.

`ollama.base_url` is the Ollama daemon endpoint as seen from the Hub process. It is not specific to Hyper-V, WSL, Docker, or another VM setup: any host/guest relationship works as long as the Hub can reach that HTTP URL. The model picker reads `<base_url>/api/tags`, Claude Code Ollama sessions receive `ANTHROPIC_BASE_URL=<base_url>`, and Codex Ollama sessions receive `OPENAI_BASE_URL=<base_url>/v1`. Do not include `/v1` or `/api/tags` in `base_url`; the Hub appends the provider-specific suffix when needed.

> The `approval` / `spawn` / `slash_cmd_sources` / `approval_pattern_sources` / `approval_profiles` / `user_prefs` sections may be appended automatically by UI actions (no hand-editing required).

### Where settings are saved

Settings are split into three categories:

| Category | Examples | Storage |
|---|---|---|
| **D1: UI display state** (per-device is natural) | sidebar width; session-list tab names, order, memberships, selection and scroll | Browser **localStorage** |
| **D2: User feature settings** (shared across devices / ports) | theme (including your own custom themes), font size, language, voice, trigger, notification sound, approval auto-switch, quick commands, usage links, favorites, session order, spawn defaults | `~/.many-ai-cli/config.yaml` under `user_prefs:`, read/written via `GET/PUT /api/user-prefs` |
| **D3: Server operation settings** | hub port, log config, approval enable/disable, slash command sources, approval pattern sources, token | `~/.many-ai-cli/config.yaml` (direct edit or dedicated Settings UI) |

`user_prefs:` (D2) survives port changes (e.g. the WSL launcher shifting from 47777 to 47877) because it is stored server-side rather than in per-origin localStorage.

Voice engine selection is the exception: `off` / `browser` stays in each browser's localStorage so each device keeps its own choice.

On first load the browser mirrors D2 values from the server. Subsequent changes are written to both localStorage (as a cache) and the server simultaneously. Any existing localStorage values are pushed to the server automatically on first run.

Approval detection patterns have an `official` / `custom` profile per provider. `official` is fetched and cached at startup from `resources/approval-patterns/{claude,codex,copilot,cursor-agent,opencode,grok,command-code,common}.md` on GitHub; `custom` is for your own edits.

Custom notification sounds are stored as a binary file at `~/.many-ai-cli/notify_sound_custom.bin`, with the MIME type recorded in `user_prefs.notify_sound.custom_mime`.

---

## Image transfer

You can send image files from the Hub UI to a wrapped session.

### Steps

1. Start `many-ai-cli serve`
2. Open the Hub UI in a browser
3. With a session card selected, send an image in one of these ways:
   - **Paste**: `Ctrl+V`
   - **Drag & drop**: drop onto the area at the bottom of the sidebar
   - **Click to choose**: click the area to open a file dialog
4. The Hub saves it under `~/.many-ai-cli/attachments/<session-id>/` and injects the path into the PTY
   - Claude: `@<saved-path>` form
   - Codex: `<saved-path>` form

### Sending to the machine a shell ssh'd into

When a shell session uses `ssh` to run an AI CLI on another machine, a path saved on this PC cannot be opened there. Enter the ssh destination (a `~/.ssh/config` Host, `user@host` or `ssh://user@host:port`) in **📤 Send to** next to the attachment area.

- From then on, images, files and long pastes attached in that session are sent over ssh to `~/.many-ai-cli/remote-attachments/` on the destination, and the destination's path is put in the input (a copy also stays on this PC)
- If a shell session has no destination chosen yet when you send an attachment (a long paste included), a window asks you to choose first: enter an ssh destination and press **Save**, or press **Read on this PC**. Your input and attachments are kept
- Key-based login only (`BatchMode=yes`). When the transfer fails, ssh's error is shown
- Files sent to the destination are removed by a later transfer once they are 7 days old
- The destination is stored per session in the browser. It is not shown for sessions that launched an AI CLI directly

#### Fetching files back from the destination

With a destination set, files can also be brought from that machine to this PC.

- To read a destination file without downloading it, click its path in the terminal and choose **👁️ Open from 〈destination〉** (or press **Open** in the **⬇ Fetch** window). It appears in a read-only view: text files and Markdown up to 1 MB, images up to 20 MB. Links inside the destination's Markdown that point to paths (not `http(s)`) are not clickable, so nothing on this PC is opened
- Click a destination path shown in the terminal (one starting with `/` or `~/`) and choose **⬇️ Fetch from 〈destination〉**, or paste the path into **⬇ Fetch** next to the attachment area
- The Hub reads the file over the same ssh and hands it to the browser as a download (where it lands follows your browser settings; the Hub keeps no copy)
- Up to 50 MB per file. Use `scp` for larger files or folders
- Relative paths are not accepted (the Hub cannot know which directory the shell is in over there)

### Verification script (Windows / PowerShell 7)

```powershell
pwsh scripts/test_attach.ps1          # run test (auto-start Hub → WS connect → send PNG)
pwsh scripts/test_attach.ps1 -KeepHub # keep the Hub running
```

---

## Shutdown, zombie protection & Hub crash resilience

Two goals are balanced here:

1. Don't let child AI sessions keep running — and billing — when the user has clearly walked away.
2. Don't lose in-flight AI work just because the Hub Web UI hit a bug, was restarted, or its console window was closed.

When the wrapper's WebSocket to the Hub drops, the wrapper **probes the Hub's HTTP endpoint** to tell *intentional disconnects* from *Hub crashes*:

| Scenario | Wrapper behavior |
|---|---|
| **Intentional disconnect** — UI `×` (dismiss), the small Windows window's Exit, or idle-timeout fired<br>(Hub HTTP responds normally) | Kill the PTY child (`claude` / `codex` / `copilot` / `cursor-agent` / `grok`) **immediately**. No grace period. |
| **Hub crash / `.exe` console closed**<br>(Hub HTTP unreachable) | Retry dial+register every 2 s for up to `wrapper_reconnect_grace_sec` (default **3600 s = 60 min**).<br>　• If Hub comes back: re-register as a new session, replay the last 64 KB of PTY output to the UI, and resume.<br>　• If the grace expires with Hub still down: kill the PTY. |
| **Browser closed but Hub still running** (no UI connected) | After `idle_timeout_min` minutes (default 60), the Hub force-disconnects every wrapper, which is then handled as the "intentional disconnect" row above. |

> **Why**: this lets you recover from a Hub-side bug, panic, or manual restart without losing your AI session — as long as the Hub comes back within the grace window. For long-running autonomous tasks (multi-hour agent loops), bump `wrapper_reconnect_grace_sec` up to e.g. 12 h (`43200`). Cases where the user *meant* to stop (dismiss, the small Windows window's Exit, browser closed and forgotten) still terminate sessions promptly.

Configuration knobs in `~/.many-ai-cli/config.yaml`:

- `hub.wrapper_reconnect_grace_sec` — `0` disables reconnect (legacy "kill immediately" behavior). Range `0`–`86400` seconds (up to 24 h). Default `3600` (60 min). Also editable in Settings (in minutes). **Applies to new sessions only** — running sessions keep the value they were spawned with.
- `hub.idle_timeout_min` — how long the Hub keeps wrappers alive when no UI is connected. `0` disables. Range `0`–`1440` minutes. Also editable in Settings.

To end all AI sessions and the app on Windows, use **Exit** or **×** on the small taskbar window. To stop only the Hub for maintenance, use `many-ai-cli stop`; closing the console window now leaves wrappers waiting for the Hub to come back rather than killing them right away.

---

## Architecture

```
AI CLI (claude / codex / copilot / cursor-agent / opencode / grok / command-code)
    └─ many-ai-cli wrap  <── PTY wrapper
           │ WebSocket
    ┌──────▼──────┐
    │  Hub Server │  127.0.0.1:47777
    └──────┬──────┘
           │ WebSocket
    ┌──────▼──────┐
    │ Browser UI  │  xterm.js / TypeScript
    └─────────────┘
```

The Hub server acts as a relay between PTY sessions and the browser UI. Each AI CLI runs inside a PTY wrapper that forwards I/O over WebSocket to the Hub, which in turn serves the browser UI.

The Hub, the PTY wrapper and the launcher are Rust (`rust/`, built into the `many-ai-cli` and `many-ai-cli-launcher` executables). The browser UI is TypeScript built from `web/` and embedded into the executable at build time. The frozen Go sources remain under `go/` and are not built.

---

## Logs

> **Session logging is OFF by default (opt-in).** No per-session `.log` file is written until you turn it on in **Settings → Log → Session log** (or set `log.session_enabled: true` in `config.yaml`). Conversation text is not stored in the SQLite history, whether or not session logging is on. That includes the two short lines per conversation shown on the Recent conversations cards (the start of the first request and of the last message): by default they are read from the AI CLI's own records and held in memory only. They are saved, with known secret formats masked and removed when you clear the history, only if you turn on **Settings → Save the card lines**; turning it off again deletes the saved ones. The reason for the opt-in is security: the `.log` stream records what the terminal showed, including any API keys, tokens, or passwords that appeared on screen — and these **cannot be reliably masked** (a password like `test1234` is indistinguishable from ordinary text). Known token patterns are masked before they are written, but that is best-effort only. Enable session logging only if you understand and accept that anything shown in the session may be persisted to disk in clear text. The Hub's own diagnostic log (`hub.log`) is independent and does not contain session content.

| Type | Path | Content |
|---|---|---|
| Hub log | `~/.many-ai-cli/logs/hub.log` | Hub server runtime logs (rotated by size; configured via the `log:` section). Independent of session logging |
| Session raw log | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.log` | Raw PTY stream for each wrapped session (includes ANSI sequences) |
| Session history (legacy) | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.jsonl` | No longer written. Files created by older versions remain until the retention sweep removes them; `log-clean` can still read them |
| Clean transcript | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.txt` | Human-readable text (ANSI / spinners / control bytes stripped), produced by `many-ai-cli log-clean` from a legacy `.jsonl` |

A wrapped session now writes only the **`.log`** file. The structured `.jsonl` event history and the automatically generated `.txt` transcript were removed: each AI CLI already keeps its own raw transcript, and a second copy only widened the places a secret could be stored.

- **`.log`** is the PTY byte stream. It still contains the terminal control codes (ANSI color, cursor moves, screen clears) that the CLI emitted, so it looks "garbled" in a plain editor — that is expected. Known token patterns, private-key blocks, and `user:password@` URLs are masked before the bytes are written, but the masking is pattern-based: a password typed as plain text is not recognized. It exists because it can be replayed to re-render the colored output and supports fast byte-range reads for the UI scrollback.
- **`.jsonl`** (legacy) was the structured event timeline. It is no longer written.
- **`.txt`** is a human-readable transcript that `log-clean` generates from a legacy `.jsonl` on request.

Session logs are local private storage (`0700` directories / `0600` files where applicable), but they can still contain prompts, file paths, and other user-provided text. Known token patterns are masked before the `.log` is written, but this is heuristic and plain-text passwords are not recognized — which is the main reason session logging is opt-in. This setting does not reach the raw transcripts that each AI CLI (Claude, Codex, …) keeps for itself; delete those with the AI CLI's own tools. Remove `~/.many-ai-cli/logs/` if you accidentally paste sensitive material.

From a session's raw-transcript dialog, the Hub UI lets you copy the full raw-log path or open its containing folder in the system file manager.

You can also regenerate a clean transcript manually:

```bash
many-ai-cli log-clean ~/.many-ai-cli/logs/sessions/<session>.jsonl -o transcript.txt
```

---

## Reporting a bug

Use **Report bug** in the Settings → Hub view of the Hub UI, or run `many-ai-cli issue`. Both paths show the complete report before opening GitHub and run a final confidential-data scrub immediately before the handoff.

```bash
many-ai-cli issue "Approval buttons do not close after one click"
many-ai-cli issue --provider codex --dry-run
```

The default report contains only the symptom, optional reproduction steps, and allowlisted environment details such as the many-ai-cli version, OS/architecture, provider/model, and browser user agent. The configuration file is never attached wholesale. If a report is too long or GitHub cannot be opened safely, the redacted Markdown is saved under `~/.many-ai-cli/reports/` for manual review and pasting.

Session-log attachment is **off by default**. It runs only after you explicitly enable it in the preview, inspect the redacted log tail, and confirm the report. It requires the `gh` CLI and creates a secret gist; secret gists are unlisted, but anyone who knows the URL can view them. Screenshots are never uploaded automatically—drop them into the GitHub Issue form yourself after it opens.

---

## Troubleshooting

### Windows first-run & security warnings (SmartScreen / Mark-of-the-Web / Defender)

Windows release binaries are not currently Authenticode-signed (`SHA256SUMS.txt` + cosign verifies release integrity, not Windows code signing). When available, prefer `winget` or `pnpm` over a browser zip download to avoid Mark-of-the-Web.

**Recommended Windows zip first-run flow (1 pass):**

1. Download `many-ai-cli-<version>-windows-x64.zip` from [GitHub Releases](https://github.com/ishizakahiroshi/many-ai-cli/releases/latest)
2. Verify the zip against `SHA256SUMS.txt` and its cosign signature ([Verify Release Artifacts](#verify-release-artifacts-checksum--signature))
3. Extract the zip to a normal folder (do not run from inside the zip preview)
4. Run `unblock-windows.cmd` in the extracted folder — it checks and clears `Zone.Identifier` only on `many-ai-cli*.exe` (and any `*.dll`) in that same folder, verifies removal, requires no admin rights, changes no persistent system policy, and does not auto-launch the app
5. Open a terminal in that folder and run `.\many-ai-cli.exe setup` (terminal launch uses `CreateProcess` and avoids Explorer's SmartScreen dialog), or start `.\many-ai-cli.exe` / `.\many-ai-cli-launcher.exe` manually

**Which Windows block are you hitting?**

| Layer | Symptom | What works |
|---|---|---|
| **Mark-of-the-Web (`Zone.Identifier`)** | Warning on browser-downloaded zip/exe | Run `unblock-windows.cmd` (or `Unblock-File`), or install via `winget` / `pnpm` |
| **SmartScreen reputation** | "Windows protected your PC" on Explorer double-click | Launch from a terminal (`many-ai-cli.exe setup`, `Hub 🖥 Server`, `many-ai-cli connect`), or proceed only after verifying checksum + cosign |
| **Microsoft Defender quarantine** | `.exe` disappears or fails to start | `Unblock-File` cannot restore quarantined files; check Windows Security → Protection history / exclusion / false-positive report |
| **Smart App Control (Windows 11)** | Strict block on unsigned `.exe` | `unblock-windows.cmd` cannot bypass it; use a remote Linux Hub without local `.exe` ([remote-server access](#if-windows-blocks-the-launcher-remote-server-access-without-local-exe)) |
| **Organization policy (AppLocker / WDAC / EDR)** | Blocked on a managed PC | Follow your organization's allowlisting process; do not disable security controls |

The Hub binds to `127.0.0.1` only, so normal local use needs no LAN or public Windows Firewall exception. The UI runs in your normal browser (WebView2 is not required).

<details>
<summary>Direct double-click of <code>many-ai-cli.exe</code> from the extracted zip (not recommended)</summary>

1. Extract the zip and run `unblock-windows.cmd`
2. Double-click `many-ai-cli.exe` (or run `many-ai-cli` with no arguments) — starts the Hub and opens `http://127.0.0.1:47777/?token=<token>` (or reopens the browser if a Hub is already running)
3. Click **"+ New Session"** in the dashboard to start a wrapped AI CLI session
4. Use **Exit** or **×** on the small taskbar window to end all AI sessions and close the app (`many-ai-cli stop` stops only the Hub for maintenance)

</details>

### Session card shows `Disconnected` immediately after spawn (Windows + pnpm-installed CLI)

If you installed Claude Code, Codex CLI, or another wrapped CLI via a package manager, the Hub may fail to spawn it with the session card flipping to `Disconnected` within a second and a 0-byte raw log. The card now also shows a short reason such as `reason: codex not found in PATH`.

The Hub inherits the `PATH` snapshot of the shell that launched it. If that shell did not have `PNPM_HOME` exported, the persistent `%PNPM_HOME%\bin` entry in your USER `Path` is not expanded by Windows at process start and the pnpm bin directory effectively drops out — so the lookup of `<provider>` on `PATH` inside the wrap subprocess fails.

**To recover:**

1. `many-ai-cli stop`
2. Open an interactive PowerShell where `$env:PNPM_HOME` resolves correctly (verify with `$env:PATH -split ';' | Select-String pnpm`).
3. From that shell, run `many-ai-cli claude`, `many-ai-cli codex`, `many-ai-cli copilot`, `many-ai-cli cursor-agent`, or `many-ai-cli grok` — the Hub will be re-spawned with the fresh `PATH` snapshot.

The output of each spawned wrapper process is appended to `~/.many-ai-cli/logs/spawn/<provider>-<timestamp>.log`.

> **v0.2.0 and later:** The Hub re-expands `%VAR%`-style entries in the inherited USER `Path` just before spawning a wrap process (reading `HKCU\Environment` and falling back to `%LOCALAPPDATA%\pnpm` when the directory exists), so this manual restart is normally no longer needed. The recovery procedure above remains as a fallback when the fix cannot resolve the variable.

### Session shows `Standby` while a workflow (ultracode, etc.) is running

For Claude Code and Codex CLI, the Hub combines PTY output with provider activity signals — unanswered tool calls in the transcript, active workflow progress, Codex turn activity, and live subagent log growth — so long quiet stretches normally stay `Running`.

For CLIs without structured transcript/workflow signals (or during brief pauses between subagents), the Hub falls back to **whether the terminal (PTY) produced output within the last few seconds** (if output is idle and no approval UI is visible, it shows `Standby`). **This is not a malfunction; the work is still in progress**, and it returns to `Running` automatically once output resumes. Unlike `Waiting` (an approval prompt), `Standby` is not asking you for input.

### A list of uncommitted files appears in the right half of the terminal (Claude Code diff panel)

In a Claude Code session, the right half of the terminal may show a file list with line counts such as `5 files changed +813 -3`. **This is not a many-ai-cli rendering glitch — it is Claude Code's own diff panel, drawn into the terminal by Claude Code itself.** many-ai-cli mirrors terminal output as-is, so the panel shows up inside the dashboard too.

If you have never touched the relevant setting, Claude Code opens the panel automatically when the terminal is **144 columns or wider** and the working directory is **a git repository** (condition verified in binaries from 2.1.258 onward). That is why it appears only in sessions whose tile is wide. Untracked files are listed with a `git add` hint instead of line counts.

To close it, send `/diff` in that session (the same command brings it back). Making the tile narrower than 144 columns also stops it. Whether the closed state carries over to new sessions is up to Claude Code, so if the panel returns in a new session, send `/diff` again.

---

## Security / Privacy

- The Hub HTTP/WebSocket server binds to `127.0.0.1` only — external hosts cannot reach it directly
- Random token in URL prevents unauthorized local access
- Token-less access is available only as an explicit opt-in for loopback / trusted private paths such as SSH local forwarding or a per-user WireGuard/Docker gateway. Configure `hub.allow_loopback_without_token: true`, narrow `hub.trusted_networks` values such as `172.19.0.1/32`, and `hub.allowed_hosts` values such as `10.8.0.1` only when that private path is already protected. Never use it with public bind addresses, reverse proxies, shared shell hosts, or broad CIDRs such as `0.0.0.0/0`. CIDRs wider than `/24` (IPv4) or `/64` (IPv6) are rejected as a config error; to reach the Hub from a wider private range such as a whole tailnet, use `hub.allowed_hosts` with the token (plus the optional PIN) instead of `hub.trusted_networks`. A dashboard opened without the token can watch sessions and answer ordinary prompts, but it cannot approve a full-access, bypass or headless child, a change to the AI CLIs, Approve all, or a high-risk prompt; open the dashboard with the token for those. <!-- secrets-scan: allow 172.19.0.1 secrets-scan: allow 10.8.0.1 -->
- **Sign in without the token from your own devices on your Tailscale tailnet (Linux, opt-in).** When the Hub is exposed as tailnet-only HTTPS with `tailscale serve`, list your Tailscale login in `hub.tailscale_logins: ["you@example.com"]` and a browser on a device of that account signs in just by opening the address (no token in the URL, so none in the browser history). The Hub trusts it only when all of these hold: the connection to the Hub was opened by root (`tailscaled`), it arrived over HTTPS, not through Funnel, and the `Tailscale-User-Login` set by `tailscale serve` matches the list. It works only with `tailscale serve` in HTTP(S) mode as the setup wizard sets it up (`tailscale serve --bg <hub port>`), with the Hub as the only thing served on that address: the Hub reads `tailscale serve status --json` and keeps asking for the token when its port is reached through a raw TCP forward (`--tcp`, `--tls-terminated-tcp`), through Funnel, or shares its `https://` address with another app (`--set-path`), or when the `tailscale` command cannot be run. Another OS user on the same machine sending the same header is refused. Tagged devices, Funnel and unlisted logins still need the token, and a configured PIN is still asked for afterwards. Available only on Linux with `tailscaled` running as root; elsewhere the token stays required.
- `many-ai-cli` itself sends no telemetry or usage data to any service
- **One person, one machine.** The Hub's administrator token is stored in its private configuration. Each updated wrapper gives its provider a separate credential in `MANY_AI_CLI_HUB_TOKEN`. It authorizes usage reports and normal child or relay operations for that live session. A process with permission to read the owner's private configuration can still obtain the administrator token. After updating the Hub and wrappers, restart existing provider sessions to replace credentials they already inherited. The command line that opens your browser carries a one-time code instead of the token: it works once, for a minute, and only for a connection opened by your own OS user. The launcher's own settings screen (`many-ai-cli-launcher -ui`) still puts its own token there, but the screen answers only connections opened by your own OS user. When the launcher opens a Hub behind SSH, neither a code nor a token goes on a command line: it starts the browser on a one-time page of its own and sends it on to the Hub from there. The launcher's settings screen and the dashboard's Server dialog do not keep a remote Hub's token in their list of connections: pressing Open checks that the forwarded port is still held by your own OS user and then trades the token through it for a one-time launch code. Before the dashboard sends the token, a PIN or a ticket, or opens its WebSocket, it asks the program on the Hub's port to prove that it holds the same Hub secret (`GET /api/hub-proof`), and sends nothing if the proof does not match. The dashboard's own sign-in cookie is signed with a key the Hub keeps only in memory, so after a Hub restart the dashboard signs in again by itself. On the computer the Hub runs on, a desktop browser keeps the sign-in only until the tab is closed, so a bookmark or the installed app for `127.0.0.1` shows "not signed in": open the dashboard from many-ai-cli (or the small window on the taskbar) each time. Phones and tablets keep the sign-in as before. Other users of the same Linux or macOS machine may be able to read command lines in the process list, which matters for the first instructions of a session started with a prompt (the dashboard's initial prompt, handoffs, orchestration children, routines, headless runs): a short one is passed on the AI CLI's command line, so on a shared machine do not put secrets in it. Run the Hub on a PC or remote host that only you use.
- The Hub runs `git` in each session's folder to show the branch and the changes. As with any Git-aware tool, a repository whose `.git/config` was written by someone else (for example one unpacked from an archive) can make Git run a command of that person's choosing. Open only repositories you trust. The Git commands the Hub runs on its own (change counts, the Git tab, turn snapshots) do not fetch objects missing from a partial clone, do not start any transport, and do not look inside submodules.

### Claude workflow journal metadata

For Claude sessions, the Hub polls local `journal.jsonl` files under `~/.claude/projects/` while a workflow is detected (`workflow.journal_enabled: true` by default). It decodes only the event `type` and `agentId` needed for aggregate started/completed counts. The `result` body is not retained, logged, forwarded, or persisted, and this journal reader does not read subagent transcript files (the subagent tree, described below, is a separate feature that does). Journal-derived state stays in memory and remains local. Set `workflow.journal_enabled: false` to disable this reader and use terminal-display detection only.

When a `Workflow` task ID can be resolved from the main session transcript, the Hub also polls the Claude Code Workflow task output file (`%TEMP%/claude/<munged-cwd>/<session-uuid>/tasks/<taskId>.output` on Windows; the OS temp directory on other platforms) while the workflow is active (`workflow.task_detail_enabled: true` by default). It decodes only the `workflowProgress` field to show each agent's label, state, most recent tool action, and a short result preview in the workflow modal. The script's return value (`result`) and `log()` output (`logs`) are never decoded into any struct and are not read. This detail is shown only in the dashboard modal — it is not logged, persisted, or sent externally. Set `workflow.task_detail_enabled: false` to disable this reader; when disabled, or when the task ID cannot be resolved, the modal falls back to the aggregate bar/count display.

Workflow-completion Web Push is a separate opt-in (`user_prefs.workflow_completion_notify.enabled: true`). Its payload contains only the session name and aggregate count such as `N/M agents`; it does not contain journal result text or agent IDs.

### Subagent tree

Separately from the Workflow journal above, the Hub can also show a "parent instruction → child → grandchild" tree of subagent (Agent-tool / `spawn_agent` / `subagents`) activity in the Workflow popup, for sessions where this is enabled (`workflow.subagent_tree_enabled: true` by default). Today this covers Claude Code, Codex, and Grok.

For a Claude session, the Hub reads the child's own `agent-<id>.meta.json` and `agent-<id>.jsonl` files under the session's `subagents/` directory (never the parent's PTY output) to learn each child's short name, type, parent/grandparent id, and depth, and reads only the head and tail of each child transcript (bounded, not the whole file) to find its most recent tool call. Completion is decided from the parent transcript's own tool-result and task-notification records, not by guessing from the child's last line. Workflow-tool children (`agentType: "workflow-subagent"`) are excluded here — they stay in the existing Workflow journal display above.

For a Codex session, a spawned child writes its own separate rollout file under `CODEX_HOME/sessions/YYYY/MM/DD/`. The Hub reads only the first line of each rollout in that day's directory (never the whole file) to learn a child's nickname/role, its parent's thread id, and its depth, and separately reads a bounded head/tail of the parent's and each child's own rollout — never more than the same budget the Claude reader uses — to resolve completion (`SubAgentActivity` `item_completed` records) and the child's most recent tool call. Only past day directories that have never been scanned before are skipped on later polls; today's directory is re-scanned when it changes.

For a Grok session, a spawned child gets its own `subagents/<id>/` directory next to the parent's own session files, but that directory only ever holds `meta.json` (once the child finishes) and `output.json` — never an `events.jsonl`. The Hub reads the parent's own `updates.jsonl` (bounded, never the whole file) for `subagent_spawned`/`subagent_finished` lifecycle events; a child is "running" from the moment its `subagent_spawned` event is seen until a `subagent_finished` event or `subagents/<id>/meta.json` resolves it, and it stays running across polls even when nothing new appears in that window. The child's own most recent tool call, if shown at all, comes from `events.jsonl` in the *sibling* session directory the event's own `child_session_id` names — not from a file under `subagents/<id>/`. Grok subagents nest one level deep only, so every node here is a direct child of the session. Enabling this reader does not change where the chat tab's own transcript comes from.

What is never read or sent: prompt text, tool results, and the child's own reply. The one exception is a short "what is it doing" summary: for Claude, built only from an allow-listed subset of a tool call's own input (`command` / `pattern` / `path` / `file_path`); for Codex, the shell command string of an `exec` tool call; for Grok, nothing — its own tool-activity events carry a tool name only, with no argument or target field to summarize. Either is truncated to 100 characters, and any other input key or tool call shape (e.g. Codex's inter-agent `send_message`/`wait` calls) is discarded before it is even decoded, so it never reaches a summary. As with the Workflow journal, this data is shown only in the dashboard popup for that session (over the session's own WebSocket) and is never logged, persisted, or sent anywhere else. Set `workflow.subagent_tree_enabled: false` to disable this reader entirely.

If you add a custom provider definition, you can opt it into this same reader by setting its `adapters.subagents` to an already-implemented key such as `subagent:claude-v1` — but only when that CLI actually writes its subagent records in the same shape and location Claude Code does; the key selects a reader, it does not translate a different record format.

### Local instruction file writes

When **Approval Buttons** is enabled, `many-ai-cli` writes only its marked approval-rules block to AI instruction files for active wrapped sessions: `~/.claude/CLAUDE.md` for Claude Code, `$CODEX_HOME/AGENTS.md` or `~/.codex/AGENTS.md` for Codex, and the project instruction root `AGENTS.md` for GitHub Copilot, Cursor Agent, and Grok (Grok reads both `CLAUDE.md` and `AGENTS.md` natively as a Claude Code-compatible harness). Claude Code gets a single import line. Every other AI CLI gets a short block (under 1,200 bytes): the Yes/No form, the done form, and the path of the full rules (a file the Hub keeps in its own settings directory), which the AI reads before it uses the other forms. A block holding the full rules, left by an earlier version, is replaced by the short one the next time a session starts. The block is idempotent and is removed when the last active wrapped session using that file ends, when Approval Buttons is disabled, or when the Hub stops. A project's `AGENTS.md` that is itself a symlink is left alone: the block is not written through it, so a repository cannot point the write at a file outside it (`many-ai-cli doctor` names that file). Folder links on the way to the project, such as a worktree junction, are followed as before. On macOS and Linux a rewritten instruction file keeps its permission bits.

### Session handoff records

`many-ai-cli` records a "handoff board" for every session (unless disabled) so that a session which hits its usage limit can hand its work off to a different AI CLI. What is allowed into a record is decided by a fixed, allowlisted record type, not by scanning free text for secrets afterward: there is no field a PTY transcript, a file's contents, a diff, or an environment variable could be put into. The free-text fields it does carry — a completion summary, an optional one-line "next step" note — are passed through the same secret-masking used elsewhere before they are written.

Records live at `~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.jsonl` under your home directory, named by the day the session number was given out and the number (session numbers are the day's running count, so the same `#<id>` on another day gets its own file; records written by earlier versions as `s<id>.jsonl` are still read) (directory `0700` / file `0600`), never inside a repository, and are removed after `handoff.retention_days` (default 14 days) by the Hub's regular maintenance sweep regardless of whether recording is enabled. Set `handoff.enabled: false` to stop writing handoff records. `many-ai-cli doctor` reports the directory's file count and oldest file age. Separately, session numbering keeps each date and its last number in `~/.many-ai-cli/session-numbers/YYYYMMDD.json`, so restarts and clock changes preserve the count for each day.

Handing a session off is always something you press, never something that happens on its own. Three ways to start it: a corner notice appears once a session's remaining quota drops below `handoff.notify_remaining_percent` (default 10%), the "handoff list" button (↪) in the sidebar opens every recorded session — including ones that already ended, or that predate the current Hub process, since the list reads the on-disk board directly instead of the live session state — and the 🌱 button on a session card opens the same thing for that session. All three open the derive dialog with **handoff** selected. The Hub renders the session's board into a one-screen markdown (identity, recent completions, recent changes, any "next step" note) and puts it in an editable field, so it is on screen before it goes anywhere. Pressing Start launches a brand-new session on the **same or a different provider**, including Codex-to-Codex, using that text as its initial instruction. The source CLI is initially selected when available. You can choose the subscription profile, model, effort, execution mode and permission tier in the same dialog; the Hub does not switch subscriptions based on remaining quota.

The board records what a session did, not what it said. Two things can be handed over alongside it to fill that gap, and the records contain **only their paths**. The predecessor's conversation log remains successor-only. A handoff memo can also be opened by an explicit action in the derive dialog, using the existing read-only Markdown preview; that request reads only a memo path already recorded on the selected board. Memo contents are never copied into a `Record` or the rendered handoff markdown.

The first is the **predecessor's conversation log**. Claude and Codex each keep their own transcript on your disk, and the Hub knows where (including when a subscription profile puts it somewhere else). Only that path is recorded on the board, and the handoff text gains a "predecessor's conversation log" section naming it and how to read it: start from the end — the last instruction and the last thing the assistant said — and reach for the last 200 lines plus `grep` if the file is large. **This route works even when the predecessor has already stopped**, which is the whole point: a Claude session that ran out of quota can still be continued in Codex. Providers whose transcript location `many-ai-cli` cannot resolve simply get no such section.

The second is a **handoff memo**. The low-quota notice carries an "ask it to write a handoff memo" button; pressing it asks the still-running session, once, to write `~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.note.md` covering its next step, unverified assumptions, open questions, and the path of any plan/bugfix md it had open. The Hub waits for the session to signal it is done, checks the file really exists, and records that path on the board (after 60 seconds with no signal it gives up and says so on screen). The memo is swept by the same 14-day retention as the board. Because writing it spends the predecessor's own tokens, it only happens when you press the button by default — `handoff.note_on_threshold` is `ask` (default), `auto` (ask for it as soon as the notice appears) or `off` (no button at all). A predecessor that has already stopped cannot write one; that is what the conversation log above is for.

The derive dialog shows each recorded memo with a **View Markdown** button, and shows the conversation-log path as before. The Markdown viewer reads a memo only when you press that button; it does not display or read the predecessor's conversation log.

The edited handoff prompt can be saved from the same dialog with **Save to board**, independently of Start. This makes a separate `~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.manual.note.md` file, records only its path, and does not start a session or spend AI tokens. The AI-written memo remains available alongside it. Both memo files follow the configured handoff retention (14 days by default).

The new session's own board records which session it continues, and the two cards show it: the successor carries a `↪ #N` chip back to its predecessor, a still-running predecessor carries a `Successor #M` chip, and the ↪ list marks the rows that were handed off. Clicking a chip switches to that session (or opens the ↪ list if it has ended). The link is display only — a successor is an equal new parent, not a child of the session it continues.

### Outbound network traffic

`many-ai-cli` is local-first, but the following outbound HTTPS requests can occur and you should be aware of them:

- **Slash command list (Hub itself)** — When the slash command picker is opened, the Hub fetches a markdown file from `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/slash-commands/{claude,codex,copilot,cursor-agent,opencode,grok,command-code}.md` and caches it for 24 hours. The source URL can be changed (or pointed to a local file path) in **Settings → Slash command sources**.
- **Approval pattern list (Hub itself)** — On Hub startup, the official approval detection patterns can be fetched from `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/approval-patterns/{claude,codex,copilot,cursor-agent,opencode,grok,command-code,common}.md` and cached for 24 hours. The source URLs can be overridden in config.
- **CLI install links (Hub itself)** — When the first-run screen or **Settings → AI CLI integrations** shows the install status list, the Hub fetches `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/install-links/defaults.json` (links to each CLI's official install instructions) and caches it for 24 hours. If the fetch fails, the list is shown without links.
- **AI Usage Links defaults (Hub itself)** — When the dashboard page loads, the Hub fetches `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/usage-links/defaults.json` (the default link to each vendor's usage page in the Settings → Usage view) and caches it for 24 hours. The source URL cannot be changed or turned off; if the fetch fails, the links built into the Hub are used.
- **Model suggestions (Hub itself)** — When New Session, the derive dialog or the spawn confirmation dialog first needs model suggestions, and when you press ↻ next to the model field, the Hub fetches `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/models/defaults.json` (the models suggested for Claude Code, Codex and Copilot, and the fallback list for Cursor Agent and Grok) and caches it for 24 hours. `models_source` in `config.yaml` changes the source URL; if the fetch fails, those suggestions are left empty and you can still type a model name.
- **Web Push notifications (Hub itself, opt-in only)** — When Push notifications are enabled, the Hub sends encrypted Web Push requests to the browser vendor's push service over HTTPS. Approval payloads include the session ID/name, provider, and a short approval-question/context excerpt; workflow-completion payloads contain only the session name and aggregate agent count. They do **not** include the Hub URL token, journal result text, or agent IDs. VAPID keys and subscriptions are stored locally in `~/.many-ai-cli/push_store.json`. Notifications can be delivered while an SSH tunnel is down, but opening the Hub from the notification still requires the tunnel and Hub to be reachable.
- **Voice input (only while in use)** — Browser mode uses the Web Speech API; in Chrome / Edge, **microphone audio is sent to the browser vendor's speech-recognition servers (Google / Microsoft)**. The Hub itself does not receive or store the audio. See also the privacy note in the voice input section.
- **Wrapped CLI traffic (the CLIs themselves)** — The CLIs you wrap (Claude Code, Codex CLI, GitHub Copilot CLI, Cursor Agent CLI, Grok Build CLI, opencode, Command Code) talk directly to their own backends over HTTPS — Anthropic, OpenAI, GitHub, Cursor, and xAI for the five official CLIs, and whichever model provider opencode or Command Code is configured to use. `many-ai-cli` only relays PTY I/O via local WebSocket; it does not intercept, log, or proxy these API requests. Whatever network behavior the underlying CLI has applies as-is.

### ⚠️ Data retention by wrapped CLIs

`many-ai-cli` does not collect or transmit your data, but **the CLIs it wraps do** — and each vendor's data-handling rules differ. Because the Hub only relays PTY I/O, the wrapped CLI's policy applies to you **as-is**.

The table below summarizes each vendor's stance as of 2026. Always verify the current terms before use.

| CLI / Backend | Used for model training by default? | Opt-out / controls | Retention |
|---|---|---|---|
| **Claude Code** (Anthropic Commercial Terms: API / Claude for Work / Enterprise / Education / Gov) | **No** — excluded by default under commercial terms | No opt-out needed; Zero Data Retention available via enterprise agreement | API logs up to 30 days, reduced to **7-day auto-delete** after 2025-09-14 |
| **Codex CLI** (OpenAI: via ChatGPT Plus / Pro / Business plans) | **Possibly** — content from ChatGPT plans can be used for training | "Do not train on my content" toggle in the privacy portal; separate "allow training on full environments" control in Codex Settings | Abuse-monitoring logs up to 30 days; ZDR / Modified Abuse Monitoring available |
| **GitHub Copilot CLI** (GitHub: Product Specific Terms, March 2026) | **Yes** — prompts are retained and used to fine-tune your private model | No explicit opt-out documented (verify current terms) | Not specified |
| **Cursor Agent CLI** (Cursor) | Verify current terms | Verify current terms | Verify current terms |
| **Grok Build CLI** (xAI) | Verify current terms | Verify current terms | Verify current terms |
| **opencode** (community CLI; routes to whichever backend you configure) | Depends on the configured backend | Depends on the configured backend | Depends on the configured backend |
| **Command Code** | Verify current terms | Verify current terms | Verify current terms |

### ⚠️ Terms-of-service change risk

Wrapped-CLI vendors may change their terms — including restricting or prohibiting third-party wrapper / automation access — at any time. If that happens, using the CLI through `many-ai-cli` could become a terms violation.

- Recent precedent: in February 2026 Google suspended accounts with `403 ToS` where third-party tools — OpenClaw, OpenCode, Pi and the 9router proxy among those named — were harvesting Gemini CLI / Antigravity OAuth credentials to reach Google's backend services. Google's statement: *"Using third-party software, tools, or services to harvest or piggyback on Gemini CLI's OAuth authentication to access our backend services is a direct violation of Gemini CLI's applicable terms and policies."* Because enforcement happens at the shared backend layer, a suspension also took out Antigravity and Gemini Code Assist access (Antigravity is Google's own product, not one of the offending tools). Accounts were reinstated after submitting a compliance form; a second violation is permanent. For this reason, **Gemini CLI is intentionally out of scope** for `many-ai-cli`.
- The same risk applies to every CLI in the table above. **Support for any wrapped CLI may be discontinued without notice** if its vendor restricts third-party automation. It is your responsibility to review each CLI's current terms before use.

### ⚠️ Stacking several of your own accounts — at your own risk

`many-ai-cli` can attach more than one subscription to Claude Code, Codex CLI, Grok Build CLI, and opencode; it does so only by pointing each session at a different configuration directory. Whether the accounts behind those profiles may be used that way is between you and each vendor. (Copilot and Cursor stay on a single login, so the question does not arise there.)

- **Holding several accounts is not prohibited as such** by Anthropic, OpenAI, or xAI. GitHub is the exception: its Terms of Service allow one free account per person.
- **Rotating accounts to keep working past a plan's limit is a different question.** Anthropic, OpenAI, and xAI each prohibit circumventing rate limits or bypassing protective measures in broad language, and a vendor may read quota stacking into it. Enforcement is theirs to decide, and a suspension is not refunded.
- **Separate entitlements used for their own purpose are ordinary use** — an employer-issued account for work and a personal one for personal projects, for example.
- **When you hit a limit, prefer the vendor's own paid route** — Anthropic's usage credits (`/usage-credits`) and OpenAI's ChatGPT credits both let you continue past the subscription limit at metered rates.
- Check the current terms yourself before stacking plans ([Anthropic](https://www.anthropic.com/legal/consumer-terms) / [OpenAI](https://openai.com/policies/row-terms-of-use/) / [xAI](https://x.ai/legal/acceptable-use-policy) / [GitHub](https://docs.github.com/en/site-policy/github-terms/github-terms-of-service)). `many-ai-cli` cannot judge whether your setup complies; using the feature is your decision and your risk.

### ⚠️ Do not share one account among multiple users

**Never share a single AI CLI account (its credentials) among multiple people** — for example by installing `many-ai-cli` on a server and pointing several users at one login. This clearly violates each vendor's terms of service.

- **Claude Code (Anthropic)**: Under the Consumer Terms, accounts are for individual use; sharing or transferring credentials (login / OAuth tokens) is prohibited. Rate limits are designed around individual usage, so multi-user access can be detected as anomalous usage and lead to account suspension (no refund)
- **Codex CLI (OpenAI)**: Sharing a ChatGPT account is likewise prohibited by OpenAI's terms
- **GitHub Copilot CLI / Cursor Agent CLI**: Both are licensed per seat (per individual); sharing violates the terms
- **Grok Build CLI (xAI)**: Access is tied to an individual SuperGrok / X Premium+ subscription; sharing the account violates xAI's terms

If multiple people need access, use one of the legitimate options instead:

- Each user **logs in with their own account** (even on a shared server, separate OS users / home directories so each person uses their own credentials)
- Switch to **API-key billing** (e.g. the Anthropic API) under an organizational agreement
- Use an organizational plan such as **Claude for Work (Team / Enterprise)** with a seat per member

`many-ai-cli` itself has no multi-user support either (see the next section, "Localhost-only by design").

### ⚠️ Important: Localhost-only by design

`many-ai-cli` is designed to be reached by your browser as **localhost**. Remote use is supported only when an SSH local forward preserves that localhost-only model. Do **not**:

- Expose a remote Hub directly from another host; use SSH local forwarding instead
- Modify the bind address to anything other than `127.0.0.1` (e.g. `0.0.0.0`, LAN IP)
- Expose the Hub UI through a reverse proxy (nginx / Caddy / etc.)
- Share the Hub URL (with its token) with anyone

The Hub UI exposes APIs that perform host-level actions (e.g. `/api/open-dir` opens folders in the OS file manager). These are only safe under the localhost assumption — exposing them externally could lead to **arbitrary folder access or information disclosure**.

### Public exposure (unsupported — at your own risk)

The only supported configuration is localhost reachability, as described above. `many-ai-cli` is distributed under the MIT License and does not technically prevent you from placing a reverse proxy in front of the Hub and exposing it publicly — but by choosing to do so, you agree to the following:

- **Public exposure is unsupported.** Questions, bug reports, and security consultations about exposed configurations will not be handled
- **Reaching the Hub is equivalent to arbitrary command execution on that host.** Direct PTY input, auto-approving prompts, and spawning new sessions are all possible; a compromise is not a hijacked web UI — it is a hijacked host
- The URL token alone is not designed to be your security boundary. If you expose the Hub, you must design, operate, and maintain layered defenses yourself — TLS, an independent authentication layer (mTLS / SSO / IP allowlisting, etc.), and rate limiting — with a full understanding of what each provides. If you cannot build such a configuration, do not expose the Hub
- The developers accept no liability whatsoever for any damage arising from public exposure, including but not limited to host compromise; leakage of data, credentials, or API keys; suspension of AI CLI accounts; and damage caused to third parties. See also the [Disclaimer](#disclaimer)

---

## Build from Source

The `develop` mainline builds the Rust application. Use Rust 1.100.1 (pinned in
`rust/rust-toolchain.toml`), Bun 1.4.5, and your platform's native compiler/linker
for Cargo's native dependencies. Go is not needed: the frozen application under
`go/` is not built, and Go 1.26.8 is only for the historical compatibility tests
and fixture tooling that expect a pinned Go.

Run from the repository root (the same commands work in PowerShell 7):

```sh
git clone --branch develop https://github.com/ishizakahiroshi/many-ai-cli.git
cd many-ai-cli

# Generate the real Web bundle first; rust/build.rs validates and embeds it.
cd web
bun install --frozen-lockfile
bun run check
bun run build
cd ..
cargo +1.100.1 build --locked --manifest-path rust/Cargo.toml --bins
```

Both executables are written under `rust/target/debug/`, with `.exe` on Windows.
For an optimized build, add `--release` to the `cargo` command; the executables are
then written under `rust/target/release/`. `make build` and `make build-release`
(see the `Makefile`) run the Web build followed by the same `cargo` command, without
the `bun run check` type check.
The launcher UI comes from `rust/assets/launcher/ui/index.html`; product resources
are no longer read from the frozen Go source tree. An ordinary source build is
not a signed release or installation/update acceptance. The [Rust packaging
guide](rust/packaging/README.md#formal-rust-release-orchestration) describes the
separate formal Windows resource/runtime and distribution requirements.

#### Cross-compilation

Release validation uses native Windows x64, Linux x64, macOS Intel, and macOS
Apple Silicon runners. The manually dispatched `rust-migration.yml` prepares
unaccepted candidates; `release.yml` uses explicit tag mode for formal artifacts.
A cross-target compilation check alone does not validate native PTY, process,
voice, or device behavior. Do not use the historical `GOOS` commands for the
Rust mainline; see the [release procedure](docs/manual_release.md).

---

## Remote server

> **Docker is not provided.** Official Docker images, container builds and the container recipes were removed from this repository. Linux binaries and SSH remote operation are the supported way to run a remote Hub; the old container files remain in the Git history.

Docker is not required for remote-server use. For a small team, normal SSH plus `tmux`, `screen`, or `systemd` can work as long as each person signs in with their own AI CLI account and has a separate OS user, home directory, working directory, and Hub port. For v0.10.0 remote setups, run the Linux binary directly.

If you do not use Docker, pay attention to these points:

- **Do not share one Linux user.** `~/.many-ai-cli/`, AI CLI credentials, logs, and caches will otherwise be mixed together.
- **Separate working directories and ports per person.** Example: user A uses `/srv/many-ai-cli/work/a` + `47777`, user B uses `/srv/many-ai-cli/work/b` + `47778`.
- **Pin Python / Node / bun tooling per project.** Use `venv` / `uv`, `nvm` / `mise`, and project-local lockfiles to avoid version conflicts.
- **Do not share one AI CLI account across users.** Each person must sign in with their own account; see "Do not share one account among multiple users" above.

---

## Uninstall

`many-ai-cli` ships as two executables (`many-ai-cli` and `many-ai-cli-launcher`) with no installer of its own. If you placed the executable yourself (the zip download), uninstall by running it with the `uninstall` subcommand from wherever you placed it. If you installed through a package manager, also remove the package with that package manager.

**Windows** — run from the folder containing `many-ai-cli.exe`:

```powershell
.\many-ai-cli.exe uninstall          # removes settings and logs (~/.many-ai-cli/)
.\many-ai-cli.exe uninstall --purge  # also removes the many-ai-cli executable itself
```

**macOS / Linux / WSL** — run from the folder containing `many-ai-cli`:

```bash
./many-ai-cli uninstall          # removes settings and logs (~/.many-ai-cli/)
./many-ai-cli uninstall --purge  # also removes the many-ai-cli executable itself
```

You will be shown exactly what will be deleted and asked to confirm before anything is removed.

| Option | What is removed |
|---|---|
| (none) | `~/.many-ai-cli/` (config, logs, attachments) and, on Windows, the sign-in entry in the Startup folder. The executable's path is printed — delete it manually. |
| `--purge` | Everything above, plus the `many-ai-cli` executable itself. |

**Manual removal** — if you prefer to delete files by hand:

1. Delete `~/.many-ai-cli/` (Windows: `%USERPROFILE%\.many-ai-cli\`)
2. Delete the executables (`many-ai-cli.exe` / `many-ai-cli`, and `many-ai-cli-launcher.exe` / `many-ai-cli-launcher`)
3. Delete the shortcuts that `setup` created (Windows: the desktop and Startup-folder "MANY-AI-CLI"; macOS / Linux: "Many AI Hub Start" and "Many AI Hub Stop")

> **Browser data is not cleared.** `uninstall` cannot reach your browser's storage. Most settings (theme, language, font size, favorites, quick commands, etc.) live server-side under `~/.many-ai-cli/` and are removed, but per-browser display state kept in `localStorage` (files-tree expansion, pane layout, scrollback size) remains. To clear it, open the tab where the Hub was running, press `F12`, and run `localStorage.clear()` in the console.

---

## License

The optional [Many Iris execution contract](docs/manual_iris-execution-contract.md)
supports authenticated capability inspection and durable request lookup. It is
disabled by default. Live provider execution and verified stop/result receipts
are not enabled by this contract yet.

MIT — see [LICENSE](LICENSE) for details.

Third-party dependency notices are provided in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and the vendored/browser-side license texts are provided in [web/src/vendor/THIRD_PARTY_LICENSES.txt](web/src/vendor/THIRD_PARTY_LICENSES.txt).

---

## Not Official / No Affiliation

`many-ai-cli` is a third-party, community-maintained tool. It is **not affiliated with, endorsed by, or officially supported by Anthropic, OpenAI, GitHub, Cursor, xAI, or Ollama**. All trademarks — including "Claude", "Claude Code", "Codex", "ChatGPT", "GitHub Copilot", "Cursor", "Cursor Agent", "Grok", "Ollama", and "Gemini" — are the property of their respective owners and are used here only for descriptive and interoperability purposes.

---

## Third-Party Apps (mobile connection)

The mobile-connection wizard suggests third-party apps (**Termius**, **Tailscale**, **WireGuard**) only as examples of clients that work with this setup. These are independent products; `many-ai-cli` is **not affiliated with, endorsed by, or sponsored by** their developers. You may use any equivalent app, and you install and use third-party software **at your own risk**. All product names are trademarks or registered trademarks of their respective owners. **WireGuard** is a registered trademark of Jason A. Donenfeld.

---

## Disclaimer

This tool is provided as-is without warranty. Use at your own risk.
