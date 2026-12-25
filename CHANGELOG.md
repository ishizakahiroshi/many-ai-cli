# Changelog

All notable changes to **many-ai-cli** (formerly `any-ai-cli`) are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Release artifacts are published at
<https://github.com/ishizakahiroshi/many-ai-cli/releases>.

## [Unreleased]

### Changed

- **Recent conversations moved to its own 🕘 tab and keeps every closed
  conversation.** One click switches to the tab it was in and continues it;
  drag a card onto another tab to open it there. Search by name or repository,
  choose how many to show, and pin the ones you return to.
- Antigravity, OpenCode, Grok Build, GitHub Copilot CLI and Cursor Agent
  conversations can now be continued too.
- Those cards show two short lines per conversation (the first request and the
  last message), read from each AI CLI's own records and held in memory only.
  Turn on **Save the card lines** in Settings to also keep them, with known
  secret formats masked, in the history database (off by default).
- A single approval question with four or more choices now lists them in one
  column (at most 640px wide) on wide screens, so the pointer travels less.
- Side-rail session tabs are back to their compact height, and Ctrl+wheel (⌘ on
  Mac) over the rail now resizes them together with their icons.
- The approval rules handed to every AI CLI are about 3.4 KB shorter (now version
  27), so less of each conversation goes to them. The forms the dashboard reads are
  unchanged.

### Fixed

- Coming back to the dashboard from another browser tab no longer shows a dark,
  empty screen for a second or two. Browsers drop the connection of a tab they
  suspended in the background; the last terminal and session list now stay on
  screen until the reconnected ones replace them. If the Hub cannot be reached
  within 5 seconds, the screen clears as before.
- Text you were still typing is no longer lost when the dashboard reconnects.
- Clicking `×` on a running session now asks before the AI is stopped.
  Stopped cards still close without that question. Closing a whole project
  asks once if any session in it is still running.
- Pressing Esc while the input still has text no longer clears that draft.
- Phone home and the session drawer now show the real running minutes, and
  phone search also filters recent conversations.
- The subagent list no longer shows an agent started by another agent as
  running after it has finished.
- A failed AI CLI update now shows what the update command itself said under
  the row, not only the exit code.
- The completion tags no longer show up in the terminal when the CLI wraps a
  line with padding spaces or repaints only the end of a summary. They are now
  hidden wherever they appear, so the tag text quoted in a sentence or a file
  is hidden in the terminal too; the text around it stays.

### Added

- **Save the settings of a session you often start, and choose them in the AI
  list.** Fill in the New Session dialog and press **☆ Save settings**; the name
  then appears at the top of the AI list. Choosing it fills in the AI, folder,
  model, subscription, approval mode and first instruction, and you press
  **Launch** after a look. With nothing saved the list is the same as before. If
  something you saved is not available now, the dialog says so instead of
  starting with other settings.
- **Work your board's picker took can open as an agent session with no one at
  the screen, for an ACP CLI you mark yourself.** Mark an ACP definition you
  added `"unattended_board_runs": true` (refused on a built-in, a terminal CLI
  and a `human_only` definition; adding it waits for your confirmation on the
  dashboard, with a danger mark) and write `board-runs.json` next to
  `board.json` (a file of its own; a Hub that only opens board work needs no
  `board.json` and writes nothing to the board). The assignee's picker (Many
  Iris) then asks
  `POST /api/board-runs` with its own writer key; the Hub opens the card only
  after the board says, to that key, that the assignee took exactly that
  request, makes a git worktree of its own for it, and sends a first prompt it
  writes from the board's words. `GET /api/board-runs/<request_id>` says how it
  went, with the masked summary of the last turn. The Hub's token does not open
  these routes, they answer only a program on the same machine, each request
  opens once (also after a restart), and the Hub writes nothing to the board
  for this work. Permission requests, later prompts and the end stay with you
  on the dashboard; every other automated path keeps refusing an ACP CLI. A
  sample definition is in `docs/samples/board-agent-acp-sample.json`. Not
  verified against a real agent yet.
- A board run tells you without its words: its permission request goes to
  ntfy and Web Push, the end of a turn and a used-up paid allowance go to ntfy.
  When the AI's allowance runs out (Anthropic's "credit balance is too low"),
  its board work stays closed for 24 hours (`409 allowance_used_up`), then one
  run is tried again, and the run's state says `allowance_used_up`. A stopping
  Hub waits up to 2 minutes for a running turn of board work, but not for one
  that waits for your answer.
- The **Agent sessions** button in the sidebar shows how many conversations
  wait for your answer (it asks the Hub every 30 seconds while the page is in
  view). The list puts those conversations first and board work next, with the
  card's number, and in a conversation the permission requests stay in view at
  the bottom, also on a phone.

## [0.14.0] - 2026-12-18

### Added

- An AI CLI you added can have more than one subscription profile. Enter the
  environment variable that moves its settings folder in Settings → AI CLI
  integrations (**Config folder variable**, `launch.config_dir_env` in a
  definition); it then appears under Subscriptions with a note that using
  several accounts is at your own risk, since companies and plans differ.
  Only the folder moves, nothing of your own settings is copied into the
  profile, **Log in** starts the CLI as is, and there is no **Check**. It
  separates accounts only for a CLI that stores its sign-in in that folder,
  not one that keeps it in the OS credential store. A variable the Hub uses
  itself (`PATH`, `HOME`, ...) is refused.

- On Linux, a browser on another device of yours can sign in to the Hub
  without the token when the Hub is reached through `tailscale serve`. List
  your Tailscale login in `hub.tailscale_logins`; opening the address is then
  enough, and no token goes into the URL or the browser history. Another OS
  user on the same machine, tagged devices, Funnel and unlisted logins still
  need the token (#60).
- The new-session form can remember the initial instruction. A checkbox under
  the field is set per launch target (Shell, Claude Code, Codex, ...): where it
  is on, the previous instruction is filled in again; other targets are not
  affected.
- **Antigravity's `agy` can run in a terminal session, only when you drive it
  yourself.** A registered terminal AI CLI can declare `"human_only": true`: it
  then starts only from the signed-in dashboard (a request with only the Hub
  token, or `many-ai-cli wrap` typed in a terminal, is refused), is never a
  child, relay, routine, board, handoff or headless target, takes no input the
  Hub writes on its own, and cannot declare headless or routine settings (it can
  still declare interactive permission modes for the dashboard). A sample
  definition (`docs/samples/antigravity-terminal-sample.json`,
  id `antigravity-cli`) is added with `provider add --definition`; it is not a
  built-in. The README describes what is allowed, the terms checked on
  2026-12-11 and why this form rests on weaker ground than ACP. Not verified
  against a real `agy` yet.
- **The Hub no longer runs an AI CLI that only a person drives on its own.** For
  an ACP provider or one declared `human_only`, the version check shows "not
  checked" with the reason, the CLI update skips it, `many-ai-cli doctor` only
  looks for it on PATH, and `provider test` does not run it. Before, the version
  check and `doctor` ran `agy --version` for the ACP sample. The child, relay
  and routine pickers no longer list them either (an ACP provider was listed
  and then refused).
- **OpenCode 2 now starts with the model and effort you choose.** The Hub reads
  the installed OpenCode's version; for version 2 it passes the model and effort
  the way version 2 takes them, signs in with `opencode auth login`, and lists
  the models of every provider. OpenCode 1, or a version the Hub cannot read,
  starts as before. An interactive OpenCode 2 session with a model chosen starts
  with `--standalone` (a server of that session's own), because a background
  server that is already running keeps the model it started with; a session
  without a model, or one you start with your own `--server` or `--standalone`,
  is not changed.
- **The Hub reads OpenCode conversations for the session's chat view**, from
  OpenCode 2's tables (or OpenCode 1's when a store has no v2 tables), in the
  data folder that session used: its subscription profile, else an inherited
  `XDG_DATA_HOME`, else `~/.local/share`. Before, the chat stayed empty and a
  subscription session pointed at the default folder.
- **OpenCode 2 subscription profiles no longer share your settings or
  background server.** A session (and the sign-in) of an OpenCode 2 profile now
  uses its own settings and state folders inside the profile, and its own
  background server port, which the Hub assigns once (from 28895 up, one per
  profile) when the profile has none. `OPENCODE_CONFIG_DIR`, which OpenCode 2
  reads its settings from instead when it is set, points at the profile's
  settings folder too. Your global OpenCode settings
  (`~/.config/opencode`) are not copied into the profile. Before, a profile used
  your global settings and the same default port as every other OpenCode, so
  an OpenCode started with other folders could stop at "Starting background
  server...". The profile's sign-in check also uses those folders, and for
  OpenCode 2 runs `opencode auth list --standalone` (without a background
  server) instead of OpenCode 1's `providers list`. OpenCode 1 profiles are
  unchanged.
- **An OpenCode subscription profile can keep your own skills and global
  instructions away from the model.** Settings > Subscriptions has a "Don't pass
  my own skills and global instructions" switch per OpenCode profile, on by
  default for a new one; existing profiles keep passing them. A session of such
  a profile starts OpenCode 2 with `OPENCODE_DISABLE_CLAUDE_CODE=1` and a rule
  that hides every skill added to the end of `OPENCODE_CONFIG_CONTENT` (your
  own JSON there is kept), so skills in `.agents` and `.claude` folders above
  the working folder are hidden too, while the working folder's `AGENTS.md` and
  `CLAUDE.md` are still read. Such a session (interactive or headless) also
  starts with `--standalone`, a server of its own, so it never joins a
  background server that another session of the profile started without the
  switch. When the switch changes, the profile's OpenCode background server is
  stopped (`opencode service stop`) before its next launch; a session already
  open keeps its setting until you close it. If the rule cannot be added (your
  `OPENCODE_CONFIG_CONTENT` is not a JSON object) or the installed OpenCode is
  version 1 or unreadable, such a profile does not start instead of passing
  them.

### Changed

- **Routine schedules use the time zone rules bundled with the Hub, the same on
  every OS.** They come from the IANA time zone database 2026f (2025b before).
  Schedules in zones whose rules changed since 2025b now follow the new rules,
  for example British Columbia from November 2026, later dates in Alberta,
  Manitoba and the Northwest Territories, and Morocco and Cuba. A zone is still
  named exactly as in the database (`Asia/Tokyo`, not `asia/tokyo`).
- **Date and time handling moved to `jiff`**, because `chrono` and `chrono-tz`
  are no longer maintained (RUSTSEC-2026-0543, RUSTSEC-2026-0555). Times in
  logs, file names, the dashboard and HTTP headers keep the same form. The local
  time zone is now read the same way on every OS: from `TZ` when it is set,
  otherwise from the OS setting (on Windows `TZ` was ignored before). On Windows,
  local times before 1970 now follow the IANA history of your zone, as they
  already did on Linux and macOS.
- **Approve all no longer answers a Claude Code or Codex prompt that the CLI's
  own record does not show as waiting.** For these two it answers only while the
  transcript has a tool call waiting for an answer; a prompt that is only on the
  screen (numbered choices, the folder-trust question at startup) waits for you.
- **An AI CLI id cannot be `common`, `declarations` or `confirmations`**, names
  the dashboard uses itself. One registered as `confirmations` before keeps
  working but cannot be read again from the dashboard.
- **Building from source needs Rust 1.100.1** (was 1.90.0).

### Fixed

- A Claude Code subscription profile now gets the reply language (`language`)
  of your default settings, so Claude no longer falls back to English after you
  add a profile. It is copied when the profile is made and kept in step at each
  launch, like the other synced preferences; a profile that should differ can
  list it in `profile_owned_keys`. Only a short language name such as
  `Japanese` or `pt-BR` is carried.
- A Claude Code child with limited permissions no longer prints six warnings
  about permission rules when it starts. The Hub stopped passing rule forms that
  Claude Code does not apply; the rules that keep the child out of Git's
  metadata and the Hub's own folder are unchanged.
- Approval popups no longer flicker between stale prompts when a CLI redraws its
  screen (for example after switching session cards): the screen is read once
  it has been quiet for a moment, and only the prompt waiting at the bottom
  counts.
- A question you already answered no longer comes back as a new popup when a
  CLI repaints its whole conversation (Antigravity does), and a popup you
  folded with ✕ stays folded: the questions an AI prints for the dashboard are
  also read only once the screen has been quiet for a moment.
- The **Raw log** button works for the Antigravity terminal sample: it opens the
  folder where `agy` keeps its conversations. A definition's `transcript` may now
  name a `root` with `dir_fallback` alone, for a CLI whose conversations cannot
  be tied to one session.
- **An AI CLI you added now gets the model and effort you choose in the
  new-session form.** When its definition passes a model (`launch.model_args`),
  the form shows the model field with the definition's names (`models.items`),
  and takes any name when `models.allow_custom` is set; when it lists effort
  levels, the chosen level is sent. Before, the form hid the model field and
  sent neither, although it showed the effort field, and the Hub refused an
  effort for an added AI. A value that would be read as a flag (`-...`) is
  refused as for the built-ins. The Antigravity terminal sample now takes any
  model name (see `agy models`). Not verified against a real `agy` yet.
- **A session of an AI CLI you added no longer shows another AI's subscription
  profile.** The new-session form sends only a profile of the AI being started,
  and the Hub no longer hands an AI you added the profile of the session the
  Hub itself was started in (a Hub started inside a Claude profile session
  labeled the new session with that profile). A start that names another AI's
  profile is refused, as before.
- A subscription profile added from the dashboard can now sign in even when your
  default settings define permission, sandbox or environment policy. Before,
  such a profile could not even open its login session, and the screen still
  said it was ready. The row now shows "Not signed in" and "Safety settings
  missing", and **Copy from default settings** copies the missing settings after
  you confirm their names. A failed login also shows its reason on the row.
- When signing in to a subscription profile failed to open its login session,
  the error always said the wrapper did not register. It now says which way it
  failed: the launch failed (with the reason the launcher gave), the session
  did not register within 20 seconds, the request was cancelled, or the Hub was
  shutting down.
- **On a Linux Hub, a screen drawn line by line on the main buffer no longer
  comes out blank.** A Linux PTY turns the `\r\n` an app writes into `\r\r\n`.
  The display filter that clears what is left of a line after a carriage return
  took the first `\r` for an overwrite and erased the line that had just been
  drawn, so the first screen of a signed-out Claude Code stayed empty and the
  pane kept saying it was starting. A run of `\r` followed by `\n` is now left
  as it is; a `\r` that really overwrites a line still clears the rest of it
  (#56).
- The 60-second tour no longer shows raw key names such as
  `first_run_tour_skip` the first time the Hub is opened. It could open before
  the translations had loaded; it now waits for them (#56).
- The 60-second tour button now accepts clicks while translations are loading.
  The tour opens when they arrive and can also start if they loaded before the
  tour was initialized (#57).
- **An agent session (ACP, such as Antigravity) now shows the agent's
  answers.** The session started and prompts were sent, but every read
  (the session list, its events and its saved conversations) was refused with
  403 "ACP sessions are driven from the signed-in dashboard only". The Hub
  required an `Origin` header as part of the dashboard's proof, and browsers do
  not send one on a same-origin GET. A GET or HEAD without `Origin` now passes
  on same-origin Fetch Metadata plus the signed UI cookie; a request that names
  an `Origin` must still name an allowed one, and every other method still
  needs one (#58).

- **Fixes in the dashboard's confirmations.** A request to change the AI
  CLIs closes itself when it expires, and a late answer says it is no longer
  waiting; requests queued behind **Later** are shown one after another; the
  relay confirmation's table is laid out again; and a confirmation waits while
  another dialog is open instead of covering it, leaving Esc to the dialog on
  top. Invisible and direction-changing characters are shown as `U+XXXX` in
  approval cards and in the child, relay and AI CLI change confirmations (the
  value sent is unchanged; a model name with such characters gets a note).
- **The child confirmation shows where the child will run**: in a new worktree
  of which repository, or in the folder itself and why (worktrees turned off,
  not a Git repository, or the same tree was asked for).
- **A dashboard opened from another device hides what only works on the Hub's
  own desktop**: opening a folder, a file in its default app or a terminal, and
  the terminal app setting. There the new-session form picks a folder in the
  page, and the log and attachment folder buttons copy the path instead.
- **The Hub's own input waits for a prompt that has just appeared.** Before it
  writes into a session (a first instruction, a board notice), the Hub reads a
  screen it has not read yet, so a prompt that appeared a moment earlier is not
  answered by that input.
- **Claude Code and Codex prompts with a longer explanation under the choices
  are recognized** while the transcript shows a call waiting for an answer (up
  to 8 lines under the choices instead of 4).
- **A done marker printed in the terminal before a Claude Code or Codex
  session's transcript is found no longer finishes the session**, and a routine
  after `/clear`, `/new` or `/resume` finishes again without Claude Code's
  status line: until the Hub learns the new transcript, a marker in the terminal
  counts too.

### Security

- **The first instruction is no longer typed into an approval prompt.** A
  child that gets its first instruction typed in (every CLI except Claude Code
  and Codex) had it pasted and Enter pressed even while it showed an approval
  prompt, such as a folder-trust question at startup, so that Enter could
  answer the prompt. The Hub now checks for an open approval before it types
  and again at the moment it writes; when one is open it types nothing and
  tells the board and the conductor that the instruction was not delivered.
  This also holds when a wrapper reconnects and the Hub sends input it had
  queued.
- **CI and release builds use Bun 1.4.5.** Bun 1.4.5 is a security release
  that updates lsquic, c-ares, SQLite, llhttp and BoringSSL, with fixes in
  HTTP/3, TLS and DNS handling. The release jobs run `bun install` with Bun
  before building the web assets embedded in every binary, so the pinned
  version, the toolchain checks and the README toolchain table move to 1.4.5.
- **Bounded Claude sessions ignore repository-local settings and block `.git`
  and Hub root access.** Bounded Claude runs now pass `--setting-sources user`
  so untrusted repository `.claude/settings*.json` hooks and allow rules do not
  load, enforce project sandbox-widening checks on all OSes, add deny rules for
  `.git` writes and the Hub private directory (`sandbox.filesystem.denyRead`
  where sandboxed), and disable `core.fsmonitor` and `diff.submodule` alongside
  `core.hooksPath` for unsandboxed bounded children.
- **Approval verification counts every unanswered tool call and uses the latest
  command heading.** Non-Bash pending tool calls in Claude's transcript now
  prevent a concurrent shell call from verifying as the sole pending command,
  explicit file-edit/create prompts no longer match scrollback shell headings,
  and heading extraction reads from the last heading on screen. A command that
  was already answered is never used to verify a later prompt.
- **Hardened Hub identity checks across Service Worker, reconnects, DOM tickets
  and PIN login.** The Service Worker no longer stores the Hub token or appends
  `?token=` to notification-click URLs, `resetHubProof()` scrubs lingering
  `?ticket=` attributes from the DOM and runs on wake/online/network errors,
  and PIN requests require a verified Hub proof (`no-token` configurations no
  longer send PINs unverified).
- **Outbound notification masking and board link filtering tightened.**
  Notification redaction now masks URL userinfo credentials, inline `-u` and
  `-p` credentials, `*_PASS=` / non-path `PWD=`, and multi-value `Cookie:`
  headers. Board `成果:` / `計画:` HTTPS links are restricted to known code
  hosting hosts or the configured board host.
- **Approving the riskiest requests needs the dashboard itself, not only the
  Hub token.** Starting a full-access, bypass or headless child, changing the AI
  CLIs or running a CLI update, Approve all, and answering a high-risk approval
  prompt (by button or by typing) need the dashboard's proof: the Hub token, a
  sign-in cookie this Hub issued and still remembers, and the dashboard's own
  address. The cookie's key now lives only in the Hub's memory, so after a Hub
  restart the dashboard signs in again by itself. A dashboard reached without
  the token (`hub.allow_loopback_without_token`, `hub.trusted_networks`) can
  still watch sessions and answer ordinary prompts, but those requests wait for
  a dashboard opened with the token. A program that holds the Hub token can
  still obtain the proof; that token can already type into any session.
- **`many-ai-cli provider add` / `remove` with a Hub running waits for your
  approval on the dashboard.** The dashboard shows the id, the command it may
  run, its arguments and environment variables, marks auto-approve arguments and
  permission modes as dangerous, and shows invisible characters as `U+XXXX`.
  Nothing changes until you approve; rejecting it, or no answer within 120
  seconds, leaves everything as it was. At most 8 changes wait at a time.
- **A relay that an AI conductor starts (`orchestrate relay`) asks you once.**
  The confirmation lists each role's AI CLI, permission tier and folder, marking
  full access as dangerous. Rejecting it, or no answer within 10 minutes, starts
  nothing; after you approve, its children start without asking, within what you
  approved, and resuming it after a Hub restart asks again. A relay started from
  the dashboard is unchanged.
- **A child in a folder outside the conductor's needs your approval, and some
  folders are refused even then.** The confirmation shows the folder the request
  resolves to. Credential and tool-settings folders (`.ssh`, `.claude`, `.aws`,
  browser profiles, gcloud and the like) and the folders above them, your home
  folder itself, a drive root, network and device paths, and a worktree of a
  repository at your home folder or a drive root are refused. With confirmations
  turned off, children stay inside the parent's folder. A conductor's own
  request can no longer raise its child's permission tier.
- **The child confirmation of an AI CLI you added says its permissions come from
  its own launch arguments** and marks a bypass argument as dangerous; asking
  for `bounded` no longer turns into full access through a fallback.
- **Bounded children are narrowed further.** A bounded Claude child commits
  only with a message on the command line (`git commit -m` / `-am`), never takes
  paths from a file (`--pathspec-from-file`), and its search tools cannot read
  the Hub's own folder; a bounded Copilot child asks before every `git add` and
  `git commit`. The Git that bounded children and the Hub itself run fetches no
  missing objects, uses no transport, never signs, and opens no editor or commit
  template.
- **Signing in through Tailscale is checked more closely.** The Hub accepts it
  only for the dashboard's own request from another device, over HTTPS through
  the root `tailscaled`; PIN attempts and push subscriptions ignore a
  `Tailscale-User-Login` header that did not come that way. It is available only
  on Linux with `tailscaled` running as root.
- **Revoke all access no longer returns a link with the new token.** Only the
  dashboard that asked receives it, after checking the Hub, and keeps it out of
  the address bar and history. A plain-HTTP browser request is accepted only for
  the address the Hub actually listens on.
- **More dangerous command lines are judged high-risk**: escaped `&` and
  redirections, options in any order and after global options, absolute paths
  to programs and commands over several lines. Approve all and auto-approval
  leave them to you.
- **Paths are checked more strictly.** Every session folder check refuses
  network and device paths; opening a folder or file on the Hub's desktop is
  checked the same way, and a remote screen cannot open folders, pick a folder
  or file on the Hub, or change the terminal app. The Files view no longer
  writes through a link that leads out of the working folder, and more
  credential files (AI CLI sign-in files, push subscriptions) are never shown.
  Downloading a file from a remote machine needs the full sign-in, and the path
  of a remote file opened through an attached SSH session reaches the remote
  side without its shell reading it.
- **Secrets are masked in everything the Hub sends out**: board updates, Web
  Push and notification titles too, with more forms recognized (variables ending
  in a secret word, `-p <password>`, quoted values with spaces, user info with
  `@`, a cut-off PEM block). A CLI update passes only the environment it needs
  and masks secrets in its saved log, its log API and the command it shows.
- **An ACP or human-only AI CLI is refused on every automated path**, including
  re-registering, re-attaching after a Hub restart and resuming a relay; a
  disabled ACP provider, or one in a folder that is too broad or a network path,
  cannot be opened. An ACP agent's permission request is answered only for its
  own conversation and never while a conversation is replayed, and Approve all
  answers it only with a one-time allow.
- **Files the Hub keeps are protected further.** An existing `config.yaml` gets
  owner-only permissions when the Hub starts, not only its folder; on Linux and
  macOS the database's `-wal` and `-shm` files get the same owner-only checks and
  links are not followed.
- **The slash-command lists fetched from GitHub**: a trial-mode Hub fetches
  nothing, a redirect is followed only to `raw.githubusercontent.com`, and a
  failed fetch keeps the list already installed.
- **An OpenCode version the Hub cannot read no longer counts as OpenCode 1** for
  a subscription profile: the profile does not start.
- **A relay's plan file reached through a link is checked again**: links
  tracked by Git and unknown folders outside are refused, while a link of your
  own that Git ignores keeps working.
- **Markdown previews drop `id` and `name` attributes** in the Files view, on
  this PC and over SSH.
- **A Tailscale login counts only when `tailscale serve` puts the Hub behind its
  HTTP(S) proxy alone.** The Hub reads `tailscale serve status --json` (kept for
  10 seconds) and takes the login, for the token-less sign-in and for PIN
  attempts, only when the Hub's port is served through tailscaled's HTTP(S)
  proxy, as the setup wizard sets it up (`tailscale serve --bg <port>`). A raw
  TCP forward (`--tcp`, `--tls-terminated-tcp`) passes on whatever headers the
  client sent, so it, Funnel, another app on the Hub's address
  (`--set-path`), or a `tailscale` command that cannot be run keeps the token
  required.
- **PIN attempts check a Tailscale login against this machine's own tailnet
  address too**, as the token-less sign-in already did. With userspace
  networking, a request another OS user loops back through `tailscaled` no
  longer counts as your device for the PIN's rate limit, device binding and
  lock notification.
- **More full-access arguments count as approving everything on their own.**
  Besides Claude Code's `--dangerously-skip-permissions`, the list now holds
  the full-access arguments the bundled AI CLIs use: Codex's
  `--dangerously-bypass-approvals-and-sandbox` and `--sandbox
  danger-full-access`, Copilot's `--allow-all` and `--allow-all-tools`, Cursor
  Agent's `--force`, OpenCode's `--auto`, Command Code's `--yolo`, and
  `--permission-mode bypassPermissions`. Starting an AI CLI you added with one
  of them asks you first, an ACP agent launched with one is refused, and a
  definition you add may pass one only in its `bypassPermissions` mode (a
  definition that passes one in another mode is refused until it is moved
  there).
- **Starting an agent session with "Skip permission checks" asks you first**,
  with the same wording as a terminal session that skips the CLI's approval
  prompts. Nothing is sent until you choose to launch; cancelling leaves the
  form as it was.
- **Signing in to an AI CLI you added starts it in an empty temporary
  folder** outside the Hub's own folder, which is removed when the sign-in
  session ends. Before, it started inside the Hub's data folder. The
  built-in AI CLIs run their own login commands as before.
- **Dependencies**: `serde_json` 1.0.157 (RUSTSEC-2026-0650), `rustix` 1.1.6,
  `ecdsa` 0.17.1 and `pin-project-lite` 0.2.19 (the earlier versions were
  yanked); `zip` and `tar`, which nothing used, are removed.

## [0.13.0] - 2026-12-07

### Added

- **`many-ai-cli provider inspect-core-receipt <run-id>`** reads a version 1
  provider receipt from standard input, prints its outcome as JSON, and exits
  with an error unless the receipt reports success for that run.

### Changed

- The built-in provider catalog, launch arguments, history and usage parsing
  now come from a pinned copy of the shared provider contract in
  [many-ai-core](https://github.com/ishizakahiroshi/many-ai-core); the pinned
  revision is recorded in `rust/assets/provider/core-contract.rev`. The seven
  built-in providers keep the arguments and settings they used before.
- The `local_taker` section of `board.json` is now read for its `key_file`
  only, which still takes a request for `local-claude` when you start it from
  the list of work handed over from the board. Every other item in the section
  (`env_file`, `interval_secs`, `timeout_secs`, `max_runs_per_day`,
  `permission_mode`, and the items the Many Iris picker reads, such as
  `repo_roots`) is accepted and ignored. Before, the Hub refused the whole
  `board.json` over an item it did not know, which stopped every write to the
  board. When the section is present the Hub logs once at start that it does
  not take work by itself.

### Removed

- The Hub's own taker, which took work handed to `local-claude` from the board
  and ran it unattended with `claude -p`, the "This PC's taker" button on the
  dashboard, and `GET`/`POST /api/local-taker` and `GET /api/local-taker/stream`.
  Taking board work without a person is done by the Many Iris picker
  ([many-iris#46](https://github.com/ishizakahiroshi/many-iris/issues/46)).
  The files the taker kept (`local-taker.json` and `logs/local-taker/` in the
  data folder) are no longer read and can be deleted.

### Security

- When a session applies OpenCode permissions, the temporary `opencode.json`
  no longer keeps the project's looser rules: allow entries, including agent
  overrides, are raised to the session's level, stricter rules are kept, and
  the denied bash patterns (such as `git push*` in the bounded tier) are
  repeated wherever a later rule could override them. Rules in the user's
  global OpenCode config and in agent Markdown files are not changed.
- A headless prompt passed to a provider as an argument that starts with `-`
  now gets a leading space, so the provider's CLI cannot read it as an option.
- The Git commands the Hub runs on its own (change counts, the Git tab's
  status, diffs and history, turn snapshots) no longer fetch objects missing from a
  partial clone and no longer start any transport, and no longer look inside
  submodules, so commands named by a submodule's own configuration (filters,
  diff drivers) do not run. In a partial clone these reads now fail instead of
  fetching, and a submodule whose content alone changed no longer shows in the
  counts, the status or a turn's diff (a submodule checked out at a different
  commit still shows). Git operations you start yourself are unchanged.
- "Open in terminal" no longer passes the folder to a terminal app you set
  (other than Windows Terminal) as an argument; the app starts with the folder
  as its working directory, so a folder name cannot be read as a command.
- The dashboard now confirms that the program listening on the Hub's port holds
  the same Hub secret (through the new `GET /api/hub-proof`) before it sends
  the token, a PIN or a ticket, and before it opens or reconnects the
  WebSocket. If the check fails it sends nothing and says so. A tab opened from
  this version cannot reconnect to an older Hub; open the dashboard again from
  many-ai-cli.
- The launcher's settings page and the dashboard's Server dialog no longer keep
  a remote Hub's token in the list of connections. "Open" asks for a one-time
  launch code at the moment you press it, after checking who listens on the
  forwarded port. Older remote Hubs without launch codes open signed out.
- Approval risk and rule matching now read a command exactly as the shell
  receives it, without collapsing runs of spaces first. A command containing a
  blank other than a space or a newline (for example a tab, a no-break space or
  a carriage return) is never rated low or approved by a rule, and a command
  that mentions `/dev/tcp` or `/dev/udp`, or reads input from a redirection
  whose target contains an expansion, always asks you.
- Notification bodies sent to ntfy or a webhook now hide more secret forms
  (common token prefixes, JWTs, `Authorization` values, `NAME=value` and
  `--option value` pairs whose name ends in token, secret, password, key and
  similar, and long random-looking strings). The setting's note now says that
  only common forms are hidden.

### Fixed

- The chat view no longer slows down quadratically on a message with many
  unclosed approval or completion markers; the text it shows is unchanged.

## [0.12.1] - 2026-12-04

(v0.12.0 was tagged but never published: the native Linux and macOS builds
failed on a clippy lint, so no artifacts were released under that tag.)

### Added

- **Approve all.** While you are at your desk, the Hub answers every approval
  prompt of the sessions you choose (a card's right-click menu) or of all
  sessions (Settings → Approval Buttons) with "approve once", like each AI's
  own skip-permissions mode. High-risk prompts still wait for your answer;
  risk is judged from the text on the screen, so a prompt whose full
  content cannot be confirmed may let a dangerous action through. Only a
  dashboard operation can turn it on, while a dashboard is open; an AI inside
  a session cannot reach the switch with its session credential. The proof is
  not a strict barrier against a local program holding the Hub token, which
  can already type into any session. It lives only in Hub memory and turns
  off when no dashboard is open for 1 minute (one left open elsewhere keeps
  it on). A banner shows while it is on, and the approval
  history marks answers it gave on this page. ACP providers are excluded.
- **`many-ai-cli owners [--session <id>] [--json]`** shows which AI session
  wrote each uncommitted hunk of the current Git work tree. It reads the edit
  records Claude Code and Codex already keep in their transcripts (no hook is
  installed) and matches them to the work tree's diff by line content. Hunks
  it cannot tell are listed first as unknown, each with its reason (no record,
  partly recorded, lines too large to be hand-written, a record that could not
  be read, older than the transcripts' retention period, only short lines,
  binary); hunks two sessions wrote are shown as mixed. A hunk is owned by the
  one session common to all its recorded lines, so a line another session
  also happened to write elsewhere in the file does not make it mixed. Sub-agent
  and workflow-agent transcripts count as children of their session; an edit
  call whose transcript keeps no edit record (as workflow agents' do) leaves
  that file unknown. The table warns when transcripts were left unread.
  `--session` marks your own hunks and your sub-agents'. `--json` adds a
  fingerprint of the diff and the index blob id of each file. It only reads:
  the index and the work tree are left untouched, untracked files are read
  within a total size limit without following links, and the Hub is not
  asked.
- On desktop, use **Position** next to the sidebar's add-tab button to move the whole tab bar above, below, or to either side of the session cards. Settings → Layout offers the same choice.
- When the tab bar is a side rail (Position: left or right), a new **Align** selector pins the tabs to the top, center, or bottom of the rail so they sit closer to where the pointer usually is. Settings → Layout offers the same choice.
- **`many-ai-cli orchestrate close --role <role> [--id <child session id>]`**
  lets a conductor close its own child, even while it is working (the newest
  child of that role when `--id` is omitted). It uses the same path as the
  dashboard ✕ and records the close and the child's previous state on the
  board (#24).
- **Headless runs show live progress** (turns, current tool, elapsed time,
  cost, last reply) on the session card, in a one-line band in the terminal
  tab and in panes. Finished headless runs stay listed with their final values
  without using a child slot or blocking CLI updates, and a stream-json run
  whose result reports an error is shown as failed even on exit 0. Cost is an
  estimate while running and the CLI's own result at the end (#14).
- **Per-run payment for headless Claude children.** Every run uses your plan
  login unless API key billing is picked for that one run in the spawn
  confirmation dialog (or asked for with `orchestrate spawn --billing-mode
  api-key --billing-profile <id> --max-budget-usd <amount>`, which always
  waits in that dialog). The key comes from the command named in the private
  `~/.many-ai-cli/headless-billing.json`, run by Claude Code itself as its
  `apiKeyHelper`; the Hub never runs it, stores a key or keeps raw output of
  such a run. API key billing exists only for a profile you create in that
  file, and each profile must state the largest budget one run may use
  (`max_budget_usd`). A run's budget must be above 0 and no larger than that
  limit, and is passed to Claude Code as `--max-budget-usd`. The approval
  must carry the dashboard's proof (its signed cookie and same-origin
  headers): one sent with the Hub token alone (as a conductor's shell has) is
  refused. That proof is not a strict barrier, since a local program holding
  the Hub token can obtain it too, so what limits the spend is that a profile
  exists only if you wrote it, and the limit you wrote in it. That limit caps
  each run, not the total: a program holding the Hub token can start as many
  runs as it likes, each up to the limit. Conflicting
  credentials, managed policy, another settings root or a Claude Code version
  not yet reviewed (2.1.295 and 2.1.330 are) stop the run before it starts,
  with the reason on its card, and it is never restarted automatically. Relay
  children cannot use API key billing (#14).
- **A plan login headless Claude run does not use an API key.** A non-empty
  `ANTHROPIC_API_KEY` (or `CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR`) in the
  environment is removed from that run's environment, and the run's own
  `--settings` always sets `apiKeyHelper` and `env.ANTHROPIC_API_KEY` to
  empty for that run only, so a key in your user or project Claude settings
  is not used. Your settings files are not changed, and runs with such
  settings keep starting. Managed policy settings rank above `--settings` and
  are not overridden. If you used headless children with an API key and no
  plan login, log in to your plan, or create a profile and approve API key
  billing per run. A run stops before it starts, with the reason on its card,
  only when its arguments already pass another `--settings` or its session
  settings cannot be written. A run whose `ANTHROPIC_BASE_URL` is non-empty
  in the end, from the environment and then `env` of your own user Claude
  settings (`settings.json`, then `settings.local.json`, in
  `CLAUDE_CONFIG_DIR` or `~/.claude`; a later empty value counts), is a local
  model route or your own gateway and keeps its key and settings as before.
  A gateway written only in a project's `.claude/settings.json` or
  `.claude/settings.local.json` does not count, because anyone can write
  those into a repository, so that run's key is switched off: put your
  gateway in the environment or your user Claude settings instead (#14).
- **Sidebar display density** can be switched between Standard and Compact in
  Settings. Compact uses one-line cards, thinner project headings and a
  details popover after a short hover. The selected-session header also shows
  an abbreviated branch that opens the same Git view as the sidebar badge
  (#27).
- **Session cards show a status frame.** A card awaiting approval gets a
  glowing orange frame, and a session that finished but has not been opened
  yet gets a quiet yellow frame (#29).
- A registered AI CLI definition can declare a `screen` section
  (`ready_markers`, `startup_blockers`, `composer_prefix`,
  `composer_end_markers`), so the conductor is told when a child sits on a
  startup screen, and a first instruction left unsent in its input box is
  retried and reported. Claude Code and Codex read their screens from the
  same section in the built-in declarations.
- **Antigravity can be used over its official ACP runtime, only when you
  drive it yourself.** A sample definition (`docs/samples/acp-agent-sample.json`,
  `connection: acp`, command `agy acp`) is added with
  `provider add --definition`; it is not a built-in. An ACP provider is refused
  on every automated path (child, relay, routine, board, automatic approval and
  retry). The README lists what is allowed and what is not. Google has not
  approved many-ai-cli individually, the terms can change, and the behavior
  against a real `agy acp` is not verified yet.
- **A registered AI CLI is handled like the built-in seven.** A definition can
  now declare its slash command source or list, scheduled-run completion, usage
  page, badge letter and order, permission modes and their launch flags, login
  arguments, model list command, input habits and ready-screen text. A routine
  can use a registered CLI, `/api/slash-commands` answers for it, and the
  dashboard reads names, badge letters, order, usage links and permission
  choices from the Hub (`GET /api/providers/declarations`) instead of fixed
  tables. The badge letter of OpenCode and Copilot is now the same on every
  screen (`O` and `P`; the chat avatar used to show `P` and `A`).
- **A registered AI CLI can declare where its conversation file lives and how
  to read it, and how its approval prompt looks.** A definition's `transcript`
  section names the folder (with `{home}` / `{env:NAME}`), how a Hub session is
  matched to a file (session id, first-line metadata, or a read-only SQLite
  table) and how to read it as chat (JSON or JSONL, role and text keys), so the
  "raw log" button and the chat view work for it. Its `approval` section chooses
  among a few prompt shapes (numbered options, single keys, button rows) and the
  wording to look for. The built-in command-code and opencode log lookups and
  all seven built-in approval detectors now read the same declarations.
- **A registered AI CLI can be told to ask its questions in the dashboard's
  format.** A definition's `instructions.rules_file` names the Markdown file in
  the project root that the CLI always reads (for example `AGENTS.md`). While a
  session of that CLI runs, the Hub keeps its question and done marker rules in
  that file and removes them when the last session ends, as it already did for
  Copilot, Cursor Agent, Grok and OpenCode (those four now read the same
  declaration). A CLI that declares no file is left alone. Until now a
  registered CLI never received the rules, so it asked with its own picker and
  no confirmation dialog appeared. Whether a given CLI follows the rules is
  not verified.
- **`provider add --definition <file>` and a feature list in `provider test` and
  Settings.** An AI can register a whole JSON definition at once (the options
  `--model`, `--letter`, `--color`, `--usage-url`, `--slash-source` and
  `--permission-mode` replace single values), and `provider add --help` now
  tells it what to research (slash command source, where conversations are
  saved and their format, approval wording and keys, permission flags, model
  list command, usage page) and to leave out what it cannot find. `provider
  test` also lists what the CLI can do as available, unavailable (with what to
  add) or unsupported, and tries the slash command source, the conversation
  folder and the model list command. Settings -> AI CLI integrations shows the
  same list for every row. Reading the remaining quota, switching subscription
  profiles and the sub-agent tree stay unsupported for a registered CLI.
- **Prompt templates can carry an optional label** (up to 12 characters,
  emoji work) that shows in front of the body in the template palette so
  similar templates are easier to tell apart. Add or edit it in the
  template's label field; leaving it blank means no label. Labels sync
  across devices with the template list, and a label-only change is
  detected in sync conflicts like any other edit.

### Changed

- Session numbers continue from the last number issued that day after a Hub restart, including when handoff recording is disabled. The Hub stores a high-water mark for each date in `session-numbers/YYYYMMDD.json` so clock rollback also preserves the count (#44).
- A provider definition's `launch.permission_args` and
  `capabilities.slash_suggestion_popup` are read as the same declarations as
  `permissions.modes` and `input.slash_submit: paste` (a value written in the
  newer section wins). A registered AI CLI's permission flags still reach it
  only through the Hub, for a mode a person confirmed.
- **The handoff, its preview and the handoff list show only the latest launch
  when a session number was reused** after a Hub restart. Older lines stay on
  disk (#46).
- winget manifests again include PublisherUrl, PublisherSupportUrl,
  LicenseUrl, ReleaseNotesUrl, Moniker, InstallerLocale, ReleaseDate (from the
  release's CHANGELOG date) and UpgradeBehavior.
- README: the PWA install note is for phones and tablets. On the PC that runs
  the Hub, open the dashboard from many-ai-cli each time.
- The UI components check lists each stale exception by file, rule, selector
  and declaration instead of only a count.
- The "finished, not opened yet" mark in the session strip at the top now uses
  the same yellow as the session card's frame.
- The dashboard's direct message section explains that conductor and relay
  children refuse messages from other Claude sessions, so it lists only what
  the conductor received.
- **Exit from the small Windows window.** Its **Exit** button and title-bar
  **×** now end all connected AI sessions, stop the Hub and close the app.
  When sessions are still running, a confirmation shows their count; with no
  running sessions, the app exits directly. Canceling or an exit failure leaves
  the window open. Minimize the window to keep working in the background.
  Duplicate end-all-sessions and Hub-stop actions have been removed from the
  browser dashboard; closing a browser tab keeps the sessions running, subject
  to the configured idle timeout. The `stop` command remains available for Hub
  maintenance.

### Fixed

- A Claude Code session opened through a linked folder (a junction or symlink),
  or in a folder whose path has a dot, underscore, space or non-ASCII character,
  showed "Not progressing" on every turn longer than 10 minutes. The Hub looked
  for the conversation log under the wrong folder name; it now names the folder
  the way Claude Code does and also follows the link to the real folder.
- After a Hub restart, a session that printed a lot while disconnected could
  keep reconnecting and dropping every few seconds until its output stopped.
  The reconnected session now continues from the output the reconnect already
  carried.
- A model change line redrawn by the CLI no longer takes the rest of the screen
  into the model name, which could put typed text into the session card and the
  handoff records. A capture longer than 80 characters is ignored. Records
  written earlier are not rewritten; they are removed after
  `handoff.retention_days`.
- Rows under **Past approvals** in the approval tab can now be clicked to open
  their session. A pending one shows its reply buttons; for earlier ones, the
  chat scrolls to that point. A row whose session has closed is not clickable,
  and says so when it was never replied to.
- With several Codex sessions in one folder, closing one of them could make an
  answered question come back, cut off where the terminal wrapped it. The Hub
  took the closed session's conversation for another session's new one,
  because Windows can leave the modification time of a file Codex still holds
  open unchanged. It now reads the time of the newest record, and leaves a
  closed session's conversation alone until something writes to it again.
- On Windows, a failed local Rust build now leaves the previous executables
  available, so a running Hub can still start child sessions.

- At window widths around 1275px the top tab row is no longer cut off on the
  right, and the approval-mode menu of the new-session form no longer
  overflows its box.
- A shell launched with a multi-shell detached-window preset now applies the
  chosen attachment destination to every shell it opens, not just the first.
- A failed child launch of a registered AI CLI now says which step failed
  instead of a bare "wrapper process launch failed", and an approval mode a
  person confirmed reaches the CLI as its own flag.
- Board notices and relay nudges wait for an approval prompt on the screen,
  including one that appeared while the wrapper was disconnected; input held
  only because the session is not ready yet is sent later instead of dropped.
- **A session number given out again no longer adds to an earlier session's
  handoff records.** Session numbers are now the day's running count: a Hub
  restarted on the same day continues above that day's numbers, and a new day
  starts from 1 while skipping numbers still on screen. Handoff records are
  named by day and number (`s20261116-6.jsonl`), and the handoff list opens
  each one by that name. Records written by earlier versions are read as they
  are and are not renamed or rewritten (#44).
- With the session-list tab bar on the left or right, the add-tab button now
  sits right after the last tab instead of at the bottom of the rail.
- Count badges on the sidebar's session-list tabs and on the approval and
  chat view tabs now overlay the tab's top-right corner instead of taking
  space inside it, so neighboring tabs no longer shift when a badge appears
  or disappears.
- Japanese voice input (browser engine) no longer puts a space between every
  word (`音声 入力 テスト` now goes in as `音声入力テスト`, `GitHub の 設定` as
  `GitHubの設定`), whichever recognition path Chrome used. Spaces between
  words that are not Japanese (`Visual Studio Code`), full-width spaces and
  line breaks stay, and other languages are unchanged. The fix comes from the
  bundled `vtype-core` engine, which now does this by default. Voice input
  also no longer adds a half-width space after each result and before the
  next recording: a space goes in only between two English words or numbers
  (`hello` `world`), so two Japanese utterances join as one sentence, as in
  the vtype browser extension.
- The native Linux and macOS release builds no longer stop on a clippy lint
  about an unneeded `mut`: the variable is only mutated on Windows.
  (This is the fix that unblocked the v0.12.x release.)
- A path a CLI wrote wrapped across two lines no longer breaks after its
  first line when the CLI pads every line with spaces up to the right edge,
  as Codex does. The padding made the automatic-wrap marker appear on lines
  that never reached the edge, so the joining rule cut a hyphen-split path
  at the first line and clicking it sent a path that does not exist to the
  Hub. A line that falls short of the edge is now joined when the next line
  still looks like the rest of the path, and the trailing padding spaces are
  dropped before joining so they cannot end up inside a different path.
- **Codex's Sent history no longer mixes in inputs from an earlier
  conversation or a child thread.** Rollout records written by a child
  thread or a non-user source are skipped, and while waiting for the new
  session's rollout to appear the Hub no longer falls back to binding an
  older conversation from before the session started.
- **The lightweight history no longer shows one session's conversation under
  another session's name.** When two sessions were opened one after the other
  and the first one answered last, its messages replaced those of the session
  now selected, also in exports and in the text handed to a new session.
  Exporting selected messages as JSON now writes only those, as Markdown and
  plain text already did.

### Security

- Orchestration and relay children launch with Claude Code's
  `crossSessionInbound: "refuse"`, so another of your Claude sessions cannot
  hand work to a child that bypasses permission prompts. The conductor keeps
  instructing children through `orchestrate send`.
- A registered AI CLI child receives its definition's approval-mode flags only
  when a person confirmed the launch, and a conductor's spawn request can no
  longer claim a risk confirmation by itself. With
  `orchestration.child_full_bypass: false`, such a child starts with no
  approval mode, matching built-in children.
- For the seven built-in AI CLIs, the approval-mode flags, the keys an approval
  answer sends and the rules file always come from the shipped declarations.
  An override or a distribution file cannot change which flag a mode such as
  `plan` turns into. A registered AI CLI's `default` mode never adds a flag.
  `many-ai-cli doctor` and the commit check also look for a leftover rules
  block in a file named by `instructions.rules_file`.
- A project `AGENTS.md` that is itself a symlink no longer gets the
  approval-rules block written through it. On macOS and Linux, rewriting an
  instruction file keeps its permission bits.
- The Markdown preview no longer trusts link marker attributes written by the
  document, and links whose target is not a well-formed http(s) URL no longer
  open in one click. The approval tab sanitizes the provider name before using
  it as a CSS class.
- Changing the definition of one of the seven built-in AI CLIs (edit, disable,
  reset, restore, recovery) now also needs the sign-in cookie the dashboard
  page gets when it loads and the browser's same-origin request headers. A
  request that carries only the Hub token, such as one from a program inside a
  session or from `many-ai-cli provider ...` while a Hub runs, is refused, so it
  cannot point the command the Hub runs for a version check at another
  executable. A dashboard left open for more than a day renews the cookie and
  sends the change again by itself. A page opened over plain http from another
  computer does not try that (the browser leaves out the headers there) and
  says to use an SSH forward or HTTPS, and cancelling during the renewal is
  treated as a cancel. Registered AI CLIs are unchanged.
- The Hub refuses a wrapper whose registration or reattach names a provider
  outside the provider id shape (lowercase letters, digits, `.`, `_`, `-`, or
  `shell`), and `many-ai-cli wrap` refuses such a name up front with the reason.

## [0.11.1] - 2026-11-21

(The `v0.11.0` tag published nothing: its release run stopped at the macOS and
Linux native builds, before signing. The fix is listed under Fixed.)

### Added

- **The slash-command picker now works with Devin CLI sessions.** Sessions
  launched as a `devin-cli` custom provider get a bundled command list
  (fetched from the repository's `devin-cli.md` source, overridable in
  Settings → Slash command sources) plus locally discovered Devin skills
  from the Devin, Cognition and `.agents` skill directories. Single-line
  inputs starting with `/` are sent as bracketed paste with a deferred
  Enter so Devin's own completion popup no longer swallows the first
  Enter and leaves commands half-typed.

- **You can see and pause the board taker on this PC.** On a Hub with
  `local_taker` in `board.json`, a header button shows whether the taker is
  working (green dot), paused (yellow) or waiting. Its dialog shows the run in
  progress, today's count against the daily limit and the next look at the
  board, and has a Pause / Resume switch: while paused no new work is taken (a
  run already going finishes), and it stays paused across Hub restarts. Recent
  runs are listed with their result, and "Show what it did" opens the run's
  steps — what claude said, the commands it ran and their output — kept on this
  PC under `~/.many-ai-cli/logs/local-taker/` (secrets masked, newest 50 runs).
  With desktop notifications on, the dashboard tells you when a run starts and
  when it ends. The board still holds the request and its result; this keeps
  only how the run went on this machine, under the board's request id.

- **The sidebar tabs can sit in a vertical rail.** A new "Sidebar tabs" choice
  in Settings → Layout switches the tab strip from one horizontal row to a
  narrow rail on the left of the session cards. Reordering tabs, dropping a
  card or a project onto a tab, and the right-click menu work the same way;
  the arrow keys switch to Up/Down. It applies only at mouse-driven PC widths
  (721px and up) — phone widths and touch screens keep the horizontal strip.
  The default stays horizontal, and the choice is stored in this browser only.
- **Quick command buttons can show a custom label.** Each quick command slot
  takes an optional short label (up to 12 characters, counting emoji as one)
  that is shown on the button instead of the truncated command. The label can
  be set in the quick-command settings list and in the edit dialog, and the
  right-click menu shows it next to the command so you can tell which button it
  is. Leaving it blank keeps the truncated command, as before.
- **A registered AI CLI can receive the approval rules.** A provider definition
  that sets `capabilities.agents_md_instructions` to `true` (for a CLI that
  reads the project's `AGENTS.md` as always-on rules, such as Devin CLI) gets
  the short approval-rules block in the project `AGENTS.md` while its session
  runs. Without it nothing is written, as before. Until now such a CLI was
  never told the approval format, so it asked through its own picker and no
  approval button appeared.
- **Board sync follows a board with safe resumption.** When the board answers
  `board_accept_handoff` with the run's `handoff.generation` (Many Iris), work
  taken with the same key is written as that run: events through
  `board_progress_handoff`, item updates with the run's `request_id` and
  `generation`, a `board_heartbeat_handoff` every 10 minutes while the
  `local_taker` run or the session started from the handed-over list is going,
  and the end through `board_complete_handoff`. Without it such a board refuses
  the writes of the writer that took the work. A board without generations is
  written to as before. See `docs/manual_board-sync.md`.
- **Each AI CLI row in the install/update list has an "Include in updates"
  switch.** It flips only `update.enabled` of that AI CLI's definition, so an AI
  CLI left out of "Update all" can be turned back on without opening settings.
- **A registered AI CLI can now offer the approval-mode picker too.** A
  provider definition's `launch.permission_args` maps `plan` / `acceptEdits` /
  `auto` / `bypassPermissions` to that CLI's own flags (for example Devin CLI:
  `--permission-mode accept-edits` / `dangerous`). New Session shows the picker
  with only the mapped modes, and the full-access mode asks for confirmation
  like the built-in CLIs. A definition without the map shows no picker, as before.
- **An AI can now add a new AI CLI with `many-ai-cli provider add`.** `provider
  list`, `provider remove` and `provider test` complete the set, and
  `provider add --help` is written for an AI agent (what to research, what to
  show you, what only you answer). `--approval-option` registers the CLI's own
  approval phrases. When another path adds a CLI, the dashboard shows "<name>
  was added" with an Undo. Removing keeps a `before-delete` history backup, but
  a removed CLI is re-added with `provider add`; restoring a deleted one is not
  supported. A separately installed older `many-ai-cli` on PATH does not have
  these commands; inside a session, use the binary in `MANY_AI_CLI_BIN`.
- **A registered AI CLI can be an `orchestrate spawn --provider` child and a
  relay role.** Any CLI the registry has enabled with a launch definition is
  accepted besides the built-in seven. A headless child needs the CLI's own
  headless definition, and it gets no built-in permission-tier or subscription
  handling.
- **Adding, changing or removing an AI CLI now reaches every open dashboard.**
  The Hub broadcasts the change, so the new-session list and the settings list
  reload in other tabs and devices without F5.
- **Settings → Usage lists every registered AI CLI, in the same order as New
  Session.** The rows come from the provider registry instead of a fixed table,
  so a custom provider such as Devin CLI appears as soon as it is registered.
  Each row links to the provider's usage page (Usage Links settings gained a
  Devin CLI field); the old "unavailable" badges and per-row info tooltips are
  gone — providers that cannot report usage through the CLI are shown as plain
  links, and remaining-quota meters still appear for the CLIs that can.
- **A screen layout preset can put the whole input area on top.** Settings →
  Layout gains a "Screen layout" selector: "Bottom" keeps the current order,
  "Top" moves the complete input area — the progress/button row, the input
  field, and the attachment/usage row — above the terminal on a mouse-operated
  desktop (721px and wider). The slash list, slash picker, prompt-template
  palette and voice bar then open downward, and the approval popup follows to
  the top by default, with "Always bottom" and the side columns still
  selectable. Phone widths and touch-first screens keep the bottom layout.
- **A console-launched Hub can move into the Windows tray with `many-ai-cli
  tray --replace`.** The tray runs `setup`, stops the old console Hub (logged
  as `tray_migration`), starts a detached Hub and reopens the browser, so
  active sessions just reconnect.
- **Settings → Hub can offer "Move Hub to tray".** On a Windows Hub started
  in a console window that has never been set up and has no tray running, the
  section shows the offer; one confirmation migrates the Hub. If external
  exposure is active it is closed first, and a failed check or close cancels
  the switch.
- **A foreground `serve` now prints a one-time tip** — `many-ai-cli setup`
  keeps the Hub running without its console window — only when the launch
  could still move to the tray.

### Changed

- **The approval-rules block written into `AGENTS.md` is now short.** Codex,
  GitHub Copilot, Cursor Agent, Grok and opencode used to get the full rules
  (about 13 KB) in their instruction file. They now get a block under 1,200
  bytes — the Yes/No form, the done form and the path of the full rules — and
  read the full rules from the Hub's own file when they need the other forms.
  An AI CLI with a budget for always-on rules (Devin CLI: 32,768 bytes in
  total) no longer loses the project's own rules while another CLI's session
  runs in the same project. A full block left by an earlier version is
  replaced on the next session start. Claude Code is unchanged (one import
  line).
- Windows の常駐は、通知領域のアイコンではなく、タスクバーの小さい窓で動いていることを示す。窓を閉じると最小化され、Hub は止まらない。
- 設定の切り替え案内、起動時の 1 行ヒント、setup の完了文を、タスクバーの小さい窓の説明に変えた。
- **On Windows, the taskbar window stays sharp at 125 % / 150 % display scaling.** Both executables now carry an application manifest (normal user rights, Windows 10/11, modern controls, DPI aware), and the small taskbar window scales its size and layout with the display and shows the app icon beside its status line.

### Fixed

- **The macOS and Linux builds compile again.** A Windows-only import in the
  taskbar window code broke the macOS and Linux release builds, and the
  release smoke test could be handed the Hub's default port by the OS and
  refuse it. Both are fixed; the Windows build was not affected.

- **The child spawn confirmation now lets you pick the subscription profile.**
  When the chosen CLI has two or more enabled profiles, the dialog shows the
  same Subscription field as the derive dialog and the new-session panel, and
  switching CLI swaps in that CLI's profiles. The child launches with the
  chosen profile; leaving it at the default (or a CLI with one profile or
  none, where the field is hidden) sends nothing and launches as before. An
  unknown, disabled or other-CLI profile is refused before the child starts,
  and switching CLI no longer carries over a profile the AI asked for on the
  previous CLI. (#43)
- **An AI CLI registered through the dashboard or API now actually launches.**
  The launcher read only the built-in and `config.yaml` definitions, so a CLI
  in the provider registry was started by its id and failed with "not on
  PATH". It now reads the same layers as the Hub.
- **Approvals in custom AI CLI sessions are detected like the built-in ones.**
  Custom sessions skipped the approval marker, native prompt detection and the
  idle-question check, so a registered CLI's "run this?" never became an
  approval button. As in the frozen Go build, only usage probes and shell
  sessions are excluded now.
- **An AI CLI added from another tab, the API or the command line now shows up
  in the new-session list without reloading the page.** The list is read again
  from the Hub each time it is opened. Before, it was read only when the page
  loaded, so a newly added AI CLI stayed missing until the dashboard was reloaded.
- **The "?" buttons in the new-session form are round and centred again.** They
  had no button style of their own, so the browser's default button squeezed the
  "?" into the lower right of a grey square.
- **Sending selected terminal text to a shell session no longer asks for
  confirmation.** "Send as-is" on the terminal's right-click menu used to open
  the browser's own confirm dialog, which pops up far from the menu and breaks
  the flow. Choosing the item is already an explicit send, so the text now goes
  straight to the session like it does for AI CLI sessions.

## [0.10.0-rc.2] - 2026-11-09

A release candidate for 0.10.0, published on 2026-11-09 so installing and
starting it the way users do could be checked before 0.10.0. npm served it
only as `many-ai-cli@next`. It was not the default install, and winget and
Homebrew were not updated. Fixes added after that tag are listed under 0.10.0.
(The `v0.10.0-rc.1` tag published nothing: its release run stopped before
signing, when the SBOM files were not uploaded.)

## [0.10.0] - 2026-11-16

This release replaces the Go implementation of many-ai-cli with a Rust one.

- **Same commands, same places for your data.** The command names, settings and
  data locations are unchanged: the configuration stays in
  `~/.many-ai-cli/config.yaml` and your data under `~/.many-ai-cli/`. Updating
  carries over your settings and your session list (sessions older than the
  retention period are removed at each start, as in v0.9.0). The text of past
  conversations is not carried over: this version no longer stores it, and the
  first start after the update deletes what v0.9.0 saved (see "Changed").
- **Going back.** Before updating, copy `~/.many-ai-cli/`. To return to the Go
  version, reinstall v0.9.0 and write the copy back. Steps:
  [Upgrading to 0.10 (Rust)](https://github.com/ishizakahiroshi/many-ai-cli#upgrading-to-010-rust).
- **No official Docker image.** Official Docker images, container builds and
  automatic updates are not part of v0.10.0, and automatic image publishing is
  stopped (see `deploy/docker/README.md`). Use the Linux binary instead.
- **Known limitations.** Starting an AI CLI session usually shows its first
  output in well under a second, but now and then it takes two to four seconds
  (measured on one machine over 24 launches: median 0.34 s, 95th percentile
  0.9 s, slowest 4.0 s). The cause has not been found.

### Fixed

- **Finished work is no longer reported as failed because of a word in its
  details.** A summary was marked "failed" (board label, high-priority
  notification) whenever it contained 失敗, エラー, failed or error anywhere, so
  reports such as "fixed the test that failed 2 of 3 runs" or "0 errors" went
  out as failures. "Failed" and "stopped" are now read from how the first
  sentence ends: text in parentheses, "none found" phrases (失敗 0 件, no
  errors) and the earlier clauses of a listing are left out. A first sentence
  that says the work is unfinished (未完了) counts as failed. A wait for your
  decision is still recognised anywhere in the summary.
- **A file path that a CLI breaks across two lines opens as one link
  again.** Some CLIs (Codex's bulleted lists, for example) end a line on a
  directory and continue the path on the next line with a few spaces of
  indent. The terminal then linked only the first half of the path, so the
  preview and "open in app" actions failed. The indent is now ignored when it
  follows a path separator or is two or more spaces wide.
- **Codex sessions started with a subscription profile can use the Codex
  Desktop browser plugins.** Codex Desktop installs its Browser and Chrome
  plugins only into your default Codex home, and Codex ignores them in a
  profile, so asking a profile session to operate Chrome stopped before it
  connected. When Codex Desktop is installed, preparing a Codex profile now
  links the profile to Desktop's bundled plugins and installs the two plugins
  into it with `codex plugin add` (once; later launches only check that they
  are there). A failed install is reported with the other profile notices and
  is tried again next time. Nothing changes without Codex Desktop.
- **Saving a file no longer fails for a moment while the Hub starts a
  process.** A child process can briefly hold the lock of a file a save just
  closed, and a save in that moment was refused as "being saved by another
  process".
  The save now tries the lock again for up to about 40 ms before refusing.
- **Review and commit details show each file's own diff.** A file name was
  passed to Git as a pattern, so the diff for `a[b].txt` also carried the
  changes of `ab.txt`, and a name Git quotes (one with a control character)
  showed "(no diff)". Each file is now matched by its exact name, and file
  names and line counts are read in Git's NUL-separated form.
- **`many-ai-cli stop` no longer ends a program that was given the Hub's old
  PID.** A Hub that ended without cleaning up (its console closed, a sign-out,
  a crash) left its PID in `hub-runtime.json`. Once the system gave that PID to
  another program, `stop` force-ended that program, and a new Hub refused to
  start while it ran. The record now also keeps the Hub process's identity
  (its creation time, plus the boot on Linux). `stop` checks it on the same
  process handle it ends, leaves a program that only holds the PID running and
  removes the stale record, and startup no longer counts that program as a
  Hub. Records written by earlier versions are judged by whether the process
  already existed when the record was written. On macOS, where a process
  cannot be identified this way, a Hub that does not answer the stop request
  is no longer force-ended: `stop` says so and leaves it to you.
- **Saving a file from the Hub no longer leaves it half written.** The editor
  wrote the new text over the file in place, so a full disk, an I/O error or
  the Hub stopping partway could leave the start of the new text followed by
  the end of the old one. The earlier content is now copied to
  `~/.many-ai-cli/tmp/save-backups` first and put back if the write fails;
  the copy is removed once the save is complete. If a save is interrupted the
  copy stays there for 7 days. The file is still written in place, so its
  links and permissions are unchanged.
- **A child started again after a timeout keeps its depth.** With
  `orchestration.max_depth` above 1 and `timeout_respawn` on, a child that
  timed out at depth 2 was started again at depth 1, so it could start
  children deeper than `max_depth` allows. The replacement now has the depth
  of the child it replaces.
- **`setup` and `uninstall --purge` handle typographic apostrophes in paths
  on Windows.** A path containing ‘ ’ ‚ or ‛ (in a user name, or in a
  OneDrive folder named after an organization) ended the PowerShell string
  early, so the shortcuts were not created and `uninstall --purge` reported
  success without removing the program. These quotes are now doubled like
  the ASCII one.
- **`doctor` reports the size of the log directory again.** Once the Hub had
  started a session, the log directory held subdirectories (`spawn/`,
  `sessions/`), and `doctor` always warned that it could not check the size
  and told you to check the read permission. Subdirectories are now counted;
  links are still not followed.
- **`doctor` checks the permissions of `config.yaml` and `~/.many-ai-cli` on
  Windows.** It said it had checked them without reading them. It now warns
  when anyone other than you, SYSTEM and Administrators is allowed in, or when
  the file takes its permissions from the parent folder.
- **The Hub no longer writes past a buffer when it reads a Git process's
  command line on Windows.** A process named `git.exe` that set an odd length
  on its own command line made the Hub write one byte beyond the buffer. Such
  a process is now treated as unreadable, so a lock it may hold is not
  removed.
- **Routine history stays bounded.** Every run was kept forever, the whole
  history was copied every 2 seconds and rewritten on every change, so a
  routine used for months made the Hub slower. Each routine now keeps its
  newest 200 ended runs (the most the run list shows) plus any run in
  progress; older runs and their request records are removed, and an older
  file is trimmed when the Hub starts. The 2-second check now copies only the
  runs in progress.
- **A long line without spaces no longer freezes the chat view.** Finding file
  paths in a reply took time that grew with the square of the line length, so
  a reply with a long hexadecimal string could stop the whole dashboard,
  approval buttons included, for seconds. Relative paths are now matched up to
  255 characters (longer ones still link when they start with `./` or `/`).
- **A save the Hub was stopped in the middle of is now reported, and the
  earlier content can be put back.** Saving in the Files tab keeps a copy of
  the file's earlier content until the new content is written. If the Hub was
  killed or the machine lost power during the write, the file stayed half
  written and the copy stayed under a random name with nothing saying which
  file it belonged to; nobody was told, and a later save deleted copies older
  than seven days. Each copy now carries a record of its file, time and size.
  When you open the dashboard, a notice lists such files with two buttons: put
  the earlier content back, or delete the copy. A copy is removed by age only
  seven days after it was first listed for you. Copies left by earlier
  versions are listed without a file name and can be deleted from the notice.
- **A provider's own flags no longer cut off the options that follow them at
  launch.** The wrapper reads its own flags and stops at the first one it does
  not know. A custom provider's model arguments (`model_args` other than
  `--model <name>`) and an effort mapping written in the provider's own flags
  (Codex's `-c model_reasoning_effort="…"`, a custom `effort_args`) were placed
  before the wrapper's remaining flags, so the first prompt, the allowed tools,
  headless mode and the UTF-8 setting that followed could be handed to the
  provider as arguments instead of being applied. These arguments are now
  passed last, after `--`.
- **Starting a Codex session no longer waits for its browser plugins to be
  installed.** The first start of a Codex profile ran `codex plugin add` for
  the bundled browser plugins and waited for it, up to the command's time
  limit, on every start while the install kept failing (for example without a
  network). The install now runs in the background: the session starts at
  once, the notice says the plugins are being installed, a failure is reported
  on the next start, and a failed install is tried again after 30 minutes.
- **A suggested commit message weighs a new file by its own size when the
  session works in a subfolder.** Untracked files are named from the
  repository root, but their line counts were read relative to the session's
  folder, so in a subfolder the count was 0 or that of another file with the
  same relative name.
- **A message with a very long run of spaces or blank lines no longer freezes
  the dashboard.** Every received chat message is tidied (trailing spaces,
  leading and trailing blank lines) whether or not the chat view is open. A
  single line of 200,000 spaces followed by a character, or as many blank
  lines inside a code block, took about 11 seconds each in V8 (the JavaScript
  engine of Chrome; measured with Node), during which the page does not
  respond. The same inputs now take under 20 milliseconds; the tidied text is
  unchanged.
- Fix the Workflow progress display while a background Workflow runs: it no longer
  reads the "Update installed" notice as a finished agent (which showed 1/1 and
  100%), shows the real count from the Workflow journal instead, and the
  "not progressing" warning is no longer shown while a background Workflow is
  still running.
- Fix Windows terminal disposal during process startup: terminate the owned Job
  and observe the root exit and an empty Job before closing ConPTY, preventing
  startup-close initialization errors. Ctrl+C input remains a separate operation.
- Shell attachment destinations can specify an SSH private key file for uploads,
  downloads, and remote file previews, including keys passed with `ssh -i` when
  connecting in the terminal.
- Keep all long pasted texts before sending, and retain the draft when an
  attachment upload fails instead of sending an incomplete message.

- **The retention settings take effect again.** `log.session_retention_days`
  (default 7), `handoff.retention_days` (14) and `log.attachment_retention_days`
  (7) were never read, so old session files, handoff records, history rows and
  attachments stayed forever. The Hub now applies them once at each start;
  zero or less keeps everything. Attachments wait one retention period after
  the first start with this version, so nothing you attached earlier is removed
  all at once.
- **Secrets saved before the masking was added are masked on the next start.**
  Existing `.log` files are masked once as a whole (so a key split across reads
  or a multi-line private key is caught), and approval texts already in the
  database are masked in place.
- **The handoff directory no longer grows by repeating the same transcript path.**
  A record was appended every time the transcript file changed, although the
  path rarely did (133 MB of a 145 MB directory in one install). A path equal to
  the previous one is skipped, and the Hub start folds the repeats already
  written; the handoff note shows the same content.
- **Sending an attachment from a shell session with no destination chosen now
  asks first.** Images, files and long pastes used to be sent silently with a
  path on this PC, which an AI running on the ssh machine could not open. A
  window now appears before sending: enter the ssh destination and press Save,
  or press "Read on this PC". Your input and attachments are kept.
- **A session's dedicated worktree is removed once its branch is merged on the
  remote, and one left behind is checked again at the next Hub start.** With
  `worktree_cleanup: delete`, closing a session now also fetches the upstream of
  the repository's current branch (`HEAD@{upstream}`, e.g. `origin/develop`) and
  counts the branch as merged when it is there, not only in the local HEAD; a
  worktree still unmerged when its session closed is judged again each time the
  Hub starts, skipping any a running session uses. An unreachable remote keeps
  the worktree and logs a warning, and the branch is never deleted. A squash or
  rebase merge on GitHub creates new commits, so it is not recognized as merged.
- **Commands an AI runs no longer write color codes into pipes and files.**
  With "Always show colors (recommended)", sessions received `FORCE_COLOR=3`
  and `CLICOLOR_FORCE=1`, and the AI CLI passes its environment to every
  command it runs, so `gh … --json`, test runners and other tools colored
  their output even when it was piped (JSON from `gh` could not be parsed).
  The setting now removes inherited `NO_COLOR`, `FORCE_COLOR`,
  `CLICOLOR_FORCE` and `CLICOLOR` instead and leaves color detection to the
  terminal pane, which still reports `TERM=xterm-256color` and
  `COLORTERM=truecolor`. "Follow the launch environment" and "No colors" are
  unchanged. Applies to newly started sessions.

- Approval rules now reach instruction files you reach through a link, such as
  a worktree or profile folder that is a junction or symlink, or a `CLAUDE.md`
  symlinked from your dotfiles. As in v0.9.0, the rules are written to the file
  the link points to, and two profiles linking one file keep the rules until
  the last of their sessions ends. Earlier Rust candidate builds silently gave these
  sessions no rules, so their AI could not offer choices as dashboard buttons. Trial runs
  still refuse links. `many-ai-cli doctor` (and Settings → doctor) now names
  live sessions whose instruction file is missing the rules.
- The ↑ up / ↓ down buttons that jump to the start or the end of a full-screen
  (alternate-screen) CLI's history no longer stop partway. They now send four
  scroll steps at a time instead of waiting for each step to be confirmed on
  screen, and treat the edge as reached once the visible text stops changing.
- Updated Tokio to 1.53.3 and the Web Push P-256 dependency to 0.14.0,
  including crypto-bigint 0.7.8 and ctutils 0.4.5 security fixes. Unix PTY I/O
  now explicitly registers its owned file descriptor under Tokio's lifetime
  contract; Web Push retains its encryption and signature wire formats.
- Windows file operations now hold the parent directory against replacement
  before opening the selected file, preventing a renamed parent from redirecting
  that open to a different file.
- One-tap approval links now bind the session's incarnation as well as its
  approval identity, so a link issued before a session is recreated cannot
  approve the replacement. Normal wrapper reconnects retain valid links;
  older token formats are rejected.
- Updated vendored DOMPurify to 3.4.17, retaining upstream license terms and
  matching the version shown in About and the frontend dependency list.
- Updated the TLS verifier and bundled root certificate dependencies to
  rustls-webpki 0.103.16 and webpki-root-certs 1.0.10, and pinned CI job Node.js
  to the 22.23.4 security release with native-build version receipts.
- Live status colors now follow the light or dark theme by default, with separate
  background and text overrides for each mode. The palette shows the mode being
  edited and can reset it without changing the other mode; legacy shared colors
  remain available in dark mode only.
- Remote browser connections now expire with their PIN session and disconnect
  on logout or PIN changes. New input and UI data are rejected after revocation;
  already accepted input drains while local screens and terminal sessions stay
  connected. Failed PIN persistence keeps existing connections authorized.
- Subscription probe and login cleanup now rechecks the exact session connection
  while dismissing it, so cleanup from an older connection cannot remove a
  reconnected session or emit a duplicate dismissal after removal.
- Cancelling uninstall, closing its input, or failing to read confirmation now
  leaves the running Hub untouched. Hub shutdown and data removal begin only
  after explicit confirmation.
- Windows release resource validation accepts the SDK's zero-to-one icon-plane
  normalization while still requiring matching icon image bytes, directory
  fields, image count, file version, and product version.
- npm packages and Linux package documentation now retain the Web dependency
  license notices from the canonical release ZIPs. Packaging rejects missing,
  empty, or inconsistent Web notices before replacing any output.
- Debug builds no longer collect temporary UI-freeze recorder events. Existing
  diagnostic files are preserved; the underlying investigation remains open.
- Windows desktop shortcuts now open the Hub and browser on the first launch,
  while sign-in starts only the tray. Setup retains the selected home and port;
  tray startup/action failures are shown instead of disappearing with the console.
- npm staging checks all four native inputs before replacing package payloads
  and verifies copied hashes. Package smoke checks require the correct Windows
  executable name and nonempty binaries instead of accepting missing payloads.
- In light mode, the footer and its detail panels now follow the light theme, <!-- doxguard: allow panel -->
  and the live status bar refreshes its saved colors after preference sync.
- The inline Usage meter now gives its remaining-quota bar the width left after
  its value and reset text, so the fill is easier to read on narrow rows.
- An approval question that the AI wrote without numbered options or
  `(Y:1/N:0)` (for example a single "May I push this?") is now shown as a
  Yes / No panel instead of the "corrupted structure" notice, and a plain report <!-- doxguard: allow panel -->
  wrapped in the approval marker no longer leaves the session waiting for
  approval. When the screen still cannot read an approval, the notice no longer
  blames a terminal redraw.

- The Git panel's read-only views (changed files, diffs and the commit-message <!-- doxguard: allow panel -->
  suggestion) no longer take `.git/index.lock`. They now run `git status` with
  `GIT_OPTIONAL_LOCKS=0` and compare HEAD with the work tree through
  `git diff-index`, which never rewrites the index, so a read stopped at its
  5-second limit can no longer leave a 0-byte `index.lock` that blocks your own
  `git add` / `git commit`. Commit, push, pull and fetch are unchanged.
- Session cards read the branch name from the repository's `.git/HEAD` file
  instead of starting `git` for it on every refresh. Starting `git` sometimes
  took longer than the 250 ms limit when many sessions were open, and the card
  then showed "(no git)" for a repository. Git is still asked when HEAD is
  detached, when the repository uses reftable, or when HEAD cannot be read. A
  repository with no commit yet now shows its branch name instead of
  "(no git)".
- Relay's change count and the clean check before an automatic worktree is
  removed no longer take `.git/index.lock` either: they ran `git status` without
  `GIT_OPTIONAL_LOCKS=0` and are stopped after 3 and 5 seconds. Every `git` the
  Hub starts (the Git panel, the branch display, relay, worktrees, turn records, <!-- doxguard: allow panel -->
  the approval-rule location and `doctor`) is now planned in one place that
  sets `GIT_OPTIONAL_LOCKS=0` and refuses a porcelain `git diff` against the
  work tree, and a test fails when new code starts `git` without it.
- Rust Hub keeps Codex sessions running through silent processing until the provider reports completion or interruption, and restores active turns outside the chat-history window after reconnection, preventing premature yellow unread-stop marks.
- The Windows Hub no longer builds a machine-wide thread snapshot every time it
  starts a child process (for example each `git` call that refreshes the branch
  display), which took more than half of the Hub's CPU. It now looks only at the
  child it just started, and releases that snapshot correctly so Hub handles do
  not accumulate.
- `orchestrate spawn` for a role that already has a live child is refused
  right away with the existing 409, before the spawn confirmation dialog opens.
  Previously the dialog opened, and the refusal came only after the user had
  chosen options and approved. `--force` still opens the dialog.
- Approval confirmations and mobile hold controls stay attached to the approval
  originally displayed. Enter activates the focused confirmation button.
  Read-only Markdown removes interactive controls, and browser policy blocks
  native form submission.
- Sending text, preparing attachments and completing voice input retain the
  originating session and preserve newer drafts when asynchronous work finishes.
- Windows terminal fallback passes its directory as data. Headless argument
  prompts require a native executable or a provider with stdin prompt transport
  when an unresolved Windows command shim would otherwise interpret the prompt.
  Trial CLI updates validate the executable selected after shim resolution.
- Instruction injection records cleanup intent before changing user files.
  Probe recovery checks identity captured from the owned process at startup;
  older or unverifiable records are retained with a warning for manual recovery.
- The Rust TLS dependency resolves to rustls 0.23.46.
- Web Push signs a normalized origin and a single contact URI. Unauthenticated
  WebSockets have a bounded wait and connection count. Concurrent in-app file
  saves report a conflict, and attachments rejected before journal acceptance
  remove only the newly created file.
- Files previews discard superseded responses and keep saves attached to the
  file and editor that started them. Git and Review tabs only reconnect to a
  matching repository, including when restoring tabs after a restart.
- History viewers discard results from closed or replaced views. Completing
  an earlier AI icon upload preserves a newly opened provider form. Memo editors
  keep IME conversion Enter separate from submitting or saving text.
- SVG files use external-open or download actions instead of an unsupported
  in-app image preview.
- **Editing a minified dependency no longer marks its unchanged text as a new
  secret.** Staged scans retain the baseline only for occurrences entirely in
  identical parts of a single-line replacement; new occurrences still block.
- **Terminal text no longer blurs at browser zoom levels other than 100%.** At
  zoom levels such as 90%, the terminal could draw every row slightly stretched,
  so text looked smeared until the layout changed again (for example when a bar
  above or below the terminal appeared or disappeared). The bundled xterm.js
  WebGL addon (0.19.0) now carries the upstream fix
  ([xtermjs/xterm.js#5607](https://github.com/xtermjs/xterm.js/pull/5607)), so
  rows are always drawn at their exact pixel height.
- Rust Hub attachment uploads now record history with the current session binding,
  fixing HTTP 500 failures that prevented images and pasted text from reaching the
  provider. WebSocket attachments also reject ended or stale session contexts.
- Hide unfinished completion tags when a terminal redraw interrupts them, while
  preserving cursor movement and the following output in the Rust trial UI.
- **The Settings icon stays at the bottom while Settings is open.** The same
  Settings, Usage and Hub buttons remain available, and the settings list can
  scroll past them.
- **Pasting into the work memo and other text fields stays in that field.**
  Pasting five or more lines (or more than 300 characters) into the memo box,
  the file editor, the commit message or any other text field turned the text
  into a "Pasted text" chip on the input bar at the bottom instead, and an
  image pasted into the memo box was also added to the input bar's
  attachments. The input bar now collects only pastes aimed at itself or at no
  text field.
- **The Detached Grid launcher shows readable labels again.** Its title,
  presets and buttons were shown as raw translation keys such as `dgl_title`.
- **Renaming a session card no longer breaks routine completion tracking or
  reattach matching.** The Hub now keys those lookups on a fixed launch-time
  label instead of the editable display label. The card's right-click "Change
  label" now opens an input dialog matching the New Session label field
  (translated menu text, current value pre-filled, blank clears back to the
  automatic title) instead of a plain browser prompt, and detached/Grid pane
  headings pick up the new name immediately.
- **Handoff allows continuing with the same CLI**, including Codex-to-Codex.
  The source CLI is no longer omitted from the destination picker; launching
  the successor and choosing a subscription remain explicit user actions.
- **Hub restarts preserve input sequence numbers and the full 2 MiB replay
  window from updated wrappers.** New instructions are no longer discarded as
  duplicate input after reconnect, and retained terminal history is no longer
  reduced to 64 KiB. Already discarded output cannot be recovered by this fix.
- **Terminal link detection avoids repeated full scans on long output.** URL
  suffixes with many unmatched brackets and Windows paths with long whitespace
  runs are processed in linear passes. Rows containing many links use a compact
  occupancy map and binary row lookup instead of scanning every earlier link
  and row, preserving link priority, targets and clickable ranges.
- **The prompt template picker is larger, and the mouse wheel now scrolls its
  list.** The picker opens wider and taller, and scrolling the wheel over it
  scrolls the list instead of the terminal behind it.
- **Files API endpoints protect repository roots and version control directories (.git, .hg, .svn).**
  Deleting, renaming, moving, creating, or editing paths within or targeting
  version control directories and root directories is rejected with 403 Forbidden
  or 409 Conflict.
- **Approval risk classification recognizes PowerShell array subexpressions `@(...)`.**
  Commands that embed arbitrary PowerShell statements via `@(...)` (such as
  `cat @(...)` or `dir @(...)`) are classified as mid-risk instead of incorrectly
  being treated as low-risk.
- **Web UI requests use Cookie and Bearer authorization instead of query tokens.**
  API calls across the web dashboard no longer include `?token=` in request URLs,
  preventing token exposure in browser history, server access logs, and shared links.
- **Dependency `golang.org/x/crypto` updated to v0.57.0**, eliminating upstream advisory GO-2025-3486.

### Added

- **The board's handed-over list shows only work this PC can take.** A request
  the board routed to someone else (devin, muse, owner, hold, ...) is no longer
  listed; one for `local-claude` is listed when `local_taker` is set up, and a
  session started for it takes the request with that writer's key.
- **Run work the board's owner handed to this PC, unattended.** With
  `local_taker` in `board.json`, the Hub looks at the board every few minutes
  and takes a request for `local-claude` that the owner handed over and routed
  from the board page, runs it with `claude -p` (an Anthropic API key from an
  env file, the title on stdin as data, in the project's listed folder), and
  writes the start, a short masked result and `done` (or the reason and
  `waiting`) onto the item. One run at a time, a daily cap and a timeout. Work a
  writer handed over or routed is never run. See `docs/manual_board-sync.md`.
- **Open files on an ssh host without any setup.** When a shell session was
  started as `ssh -i <key> user@host`, right-clicking an absolute path (`/…` or
  `~/…`) in the terminal now offers "Open from user@host" (read-only modal) and
  "Fetch" — no attachment destination needs to be set first. It is read-only and
  never changes where attachments are sent. Connections that use `-p`, `-J`, `-F`
  or `-l` are not detected; set the destination by hand for those.
- **Start work the board's owner handed over.** When the owner of an MCP board
  (for example Many Iris) hands a piece of planned work to an AI, the Hub's
  sidebar shows "Work handed over from the board" for the projects listed in
  `board.json`. Choosing one opens the ordinary new-session form with the
  project's folder and the work's title filled in; nothing starts until you
  press Launch. The session then takes the request on the board
  (`board_accept_handoff`), and its start, summaries and end are written onto
  the handed-over item instead of a new `session/<id>` item. A request someone
  else took first leaves the session an ordinary one. See
  `docs/manual_board-sync.md`.- **A commit named in a finished-work summary links to its GitHub page on the
  board.** When a summary has no `成果:` link but names a commit by its hash
  (7 or more characters, for example "pushed 0a1b2c3d"), and that commit is on
  a branch of `origin` on GitHub, the note on the board gets the commit's page
  as its link. A commit that is not pushed gets no link, and the repository's
  newest commit is never guessed: with several sessions in one repository it
  may be another session's work.
- **Input buttons live inside the progress band, and up to 10 quick commands.**
  On a wide screen the buttons stay in the band that shows the working message.
  Drag a button by its corner grip and drop it between others to reorder them
  (the others slide aside, as on a phone home screen); they can no longer be
  placed outside the band, and only the order is saved, so opening the sidebar
  or resizing the window no longer leaves them behind. Drag the divider between
  the message and the buttons to widen or narrow the button area (double-click
  to reset). Right-click anywhere on the band to list your quick commands: tick
  to show or hide a button (the command is kept), edit, delete, or add a new
  one, up to 10 (hidden ones count). The same list is in Settings. Your earlier
  free positions are converted to an order the first time, and your existing
  five quick commands are unchanged.
- **Note whether each subscription can use browser control.** Whether an AI can
  drive Chrome through the browser extension depends on the account the
  extension is signed in to, so one subscription may work and another may not.
  In Settings, each subscription now has a "Browser use" choice (Unknown /
  Works / Does not work), and the session launch form shows it next to the
  subscription when you have set it. It is only a note you keep: many-ai-cli
  does not detect it and never blocks a launch because of it. Unknown (the
  default) shows nothing.
- **Progress on an MCP board (opt-in).** Put a `board.json` next to
  `config.yaml` to have sessions started in the repositories you list written
  to an MCP board (for example a Many Iris board): an item when the session
  starts, each DONE summary as a note, and `done` when it ends. Nothing is sent
  without the file, for unlisted repositories, or in trial runtimes. The writer
  key is read from a file you name and never logged. See
  `docs/manual_board-sync.md`.
- **Board work is named and filed under its plan.** With `board.json` in
  place, a session's item is renamed from its first DONE summary (date,
  provider, first sentence) instead of staying "claude: Claude". A summary may
  end with `計画: <path or URL>` and `成果: <https URL>` (the approval rules,
  now version 26, tell the AI about them): the work is put under the board
  item whose source is that plan, a plan file that exists in the repository but
  has no item yet gets one (title from its first heading; file contents are
  never sent), and the outcome URL becomes the link of that note. When later
  summaries name another plan, the work continues in a new item, so each plan
  lists the work done for it. Without those lines everything is written as
  before.

- Record the current sidebar tab name on newly created work memos and show it with each memo.
- Add an opt-in Many Iris MCP execution-contract boundary with separate bearer
  authentication, a durable request journal, pinned grant revisions and exact
  session-bound stop requests. Live provider execution stays disabled: existing
  session termination does not prove process-tree cessation or task success.
  See [the contract's current limits](docs/manual_iris-execution-contract.md).
- Let the multi grid follow the sidebar tabs. A new "This tab only" scope, next
  to "This project only" and "All", lays out just the sessions of the tab selected
  in the sidebar; switching tabs swaps the grid, and the frame shrinks to fit the
  number of sessions, so a tab with a single session fills the screen. Each tab
  remembers the view it was last showing (multi or single) and returns to it when
  you switch back; a tab you have never opened keeps the current view. The scope
  stays one setting per device, and you can pin it to a single tab from the strip
  above the grid. "This tab only" can also be the default for opening multi
  (Settings, the multi layout popup, and the narrow-screen switcher).
- Let the multi grid show one project at a time. The strip above the grid now
  lists each project with its session count (plus "All"); clicking one lays out
  only that project's sessions and opens the same project in the sidebar. When
  you open multi from its tab it asks whether to show this project or everything,
  with an option to remember the answer; the default (ask every time / this
  project only / all) can also be changed from the multi button's layout popup
  and in Settings. Pin a pane to keep it in the grid first; sessions that do not
  fit are listed by number in the strip and swap into the focused pane when
  clicked. An optional setting grows the grid (up to 6×3) instead. Before any
  project has been opened, "this project only" uses the selected session's
  project.
- Add the separately selected `iris-owned-dispatch/1` HTTP profile for isolated
  synthetic launch-port acceptance. Admission pins fixed operator policy before
  the one-use dispatcher; lost responses retain the original request identity.
  Native observations do not enable task success, effects proof or handoff, and
  the normal Hub keeps live provider dispatch disabled.
- Add trusted local, immutable fixed-payload verification records, pinned before
  owner startup and bound to the exact artifact and execution. Comparisons stay
  separate from task success, effects and live HTTP execution capabilities.
- Draw the state symbol in each multi grid and detached grid pane header with
  the same symbols and rules as the session card (including waiting for input,
  starting, and finished-but-unread), and keep it in step with the card.
- Right-click a file path or URL in the terminal to open the same menu as a
  left click. The terminal's context menu is now installed the same way in the
  single view, the multi grid and the detached grid. Right-clicking a selection
  that contains the link still copies as before.
- Allow editing quick commands by right-clicking their buttons.
- Open the Files tab beside the terminal instead of replacing it. Clicking
  Files while viewing a terminal now adds Files as a split pane next to the
  CLI (drag the border to resize; close the pane to return to the full
  terminal). A file chosen in that pane opens in the centered preview modal,
  which can still be popped out to its own window. On narrow screens, and from
  the chat/Git/other views, Files still switches the whole view as before.
- Show a "starting" state for new in-window CLI launches until the correlated
  terminal's first screen arrives, and no longer hold the display for saving
  launch preferences. A launch from the single view stays in the single view
  and opens the new session there; it no longer turns the view into a split
  multi grid. A launch from a multi grid that is already open shows the state
  in its own pane, and the other panes remain usable.
  While the starting screen is up, the session card shows the green spinning
  ring instead of a static dot.
- Add a trusted internal Iris dispatch coordinator with one-use durable claims,
  bounded startup queues and exact-session cancellation. Wrapper registration
  and native root startup stay separate; live HTTP execution remains disabled.
- Persist Windows PTY-owner local-tree cessation observations and independently
  hashed, bound artifact reports across Hub disconnects. Add one-use durable
  spawn claims, fixed operator grant manifests with revision checks, and
  authenticated read-only owner evidence inspection. These records keep remote
  effects and business outcome acceptance unverified; live dispatch stays off.
- **Files on the ssh destination can be opened without downloading.** With a
  destination set in a shell session, clicking a path the remote AI printed
  offers "👁️ Open from <destination>" next to "⬇️ Fetch", and the "⬇ Fetch"
  window gained an "Open" button. The Hub reads the file over the same ssh and
  shows it in a read-only view: text files and Markdown up to 1 MB, images up
  to 20 MB; anything else asks you to use Fetch. Paths inside the
  destination's Markdown (relative, `/…`, `file:`) cannot be clicked, so no file
  on this PC is opened by mistake; `http(s)` links work as before.

- **The slash-command lists gained 22 commands and 5 refreshed descriptions.**
  New in Claude Code: `/claude-in-chrome`, `/rate-limit-options`, `/slides`,
  `/update-config`, `/usage-credits`, `/web-setup` and `/workflows`. New in
  Codex: `/agents`, `/cd`, `/export`, `/pwd`, `/recap`, `/warnings` and
  `/worktree`. New in OpenCode: `/copy`, `/fork`, `/rename`, `/timeline` and
  `/update`. New in Command Code: `/learn` and `/rc`. New in Copilot:
  `/sandbox`. The Claude Code descriptions of `/agents`, `/design-sync`,
  `/fork`, `/import` and `/review` were updated
  (`resources/slash-commands/`).
- Foreground Hub startup displays its logo, build version, actual runtime and
  connection instructions in an interactive terminal. Background launches and
  redirected output do not receive the authentication URL. npm update guidance
  now includes rerunning setup to refresh shortcuts after package paths change.
- The authenticated Hub AI launch shell preference now controls new interactive AI wrapper sessions: `auto` preserves the existing launch path, while Windows `pwsh` and `cmd` choices wrap the resolved launch and preserve provider arguments as data. Explicit unavailable or unsupported routes fail with an explanation instead of silently falling back; headless, login, usage-probe, subscription-login, and Shell provider launches remain unchanged.
- **Project headings can be dragged onto a session-list tab.** Dropping a
  heading moves every root session of that project that currently belongs to the
  selected tab, children included; the same project's roots in other tabs stay
  put, and dropping on the already selected tab does nothing.
- **Attachments reach the machine a shell session ssh'd into.** In a shell
  session, the new "📤 Send to" button next to the attachment area takes an ssh
  destination (a `~/.ssh/config` alias, `user@host` or `ssh://user@host:port`).
  Images, files and long pastes are then also written to
  `~/.many-ai-cli/remote-attachments/` on that machine over ssh, and the
  destination's path is put in the input instead of a path on this PC. Key-based
  login only (`BatchMode`); ssh's own error is shown when the transfer fails.
  Files there that are 7 days old are removed by the next transfer. The setting
  is kept per session in the browser; provider sessions are unchanged.
- **Files can be fetched back from that machine.** With a destination set,
  clicking a path the remote AI printed (starting with `/` or `~/`) offers
  "⬇️ Fetch from <destination>", and the new "⬇ Fetch" button takes a pasted
  path. The Hub reads the file over the same ssh and hands it to the browser as
  a download; nothing is kept on this PC. Up to 50 MB per file; relative paths
  are refused because the Hub cannot know the remote working directory.
- Input controls can be placed independently across the app. On desktop they
  start beside the live status display instead of occupying the composer;
  existing saved positions are retained and Reset restores the new default.
  Only the small grip on each control's top-right corner starts a move, so
  clicking the control itself never drags it. Ctrl+wheel (⌘+wheel on macOS)
  over a control resizes that control from 50% to 400%. A "⌂ Reset layout"
  button left of Raw log restores default positions (sizes are kept); Settings
  → Reset to default restores both. The ⇄ side-flip button in the input bar is
  removed; each side is still chosen in Settings.
- The persistent footer now has one Settings entry. Each open starts at General, which stays in the Settings navigation; the new Usage and Hub destinations there keep provider links, exposure status, QR connection, shutdown confirmations, and bug reporting.
- Shared Web UI buttons, modal frames, focus styles and general SVG icons now reuse the existing themes. Hub confirmation actions use shared localized labels such as "更新しない / 更新する"; shutdown keeps its distinct choices and the token footer keeps its dedicated palette. A CI guard prevents new appearance and confirmation-label duplication.
- Paths inside work memos now open the same context menu as paths in the CLI screen (right-click).
- **Browser-local session-list tabs.** Group multiple
  session cards into tabs, add and rename tabs, reorder by drag or keyboard menu,
  and move root families using drag/drop or a destination chooser. Safe tab deletion
  preserves sessions and history. Names, order, lifecycle identities, selection and
  scroll offsets are stored separately from synchronized preferences. Inactive tabs
  show live waiting/approval counts; touch holds and keyboard menus provide movement
  alternatives. Missing ancestors defer a family move until reconnect resolves it.
  Rust ordinary/grid/orchestration launches now carry an optional bounded request
  correlation value through trusted registration and ordered live/snapshot updates.
  The Web assigns only confirmed lifecycles to the tab captured at launch, preserves
  manual moves on reconnect, and opens grids only for matching accepted starts.
  Legacy callers can omit the field; Go and the frozen generated Rust message are unchanged.
  Product/Windows UI acceptance remains a separate gate for this draft.
- **Place input controls independently where you need them.** Send, microphone,
  clear input, templates, quick commands and the other input toolbar buttons each
  have a small grip. Drag it with a mouse or touch to move that control anywhere
  within the input box. Positions are saved in this browser and kept inside the
  box on resize. The input toolbar order reset restores all positions.
- **Child limits now distinguish human approval from automatic creation.**
  Individually approved children and children launched from the UI allow up to
  256 per parent. Automatic creation defaults to 10, adjustable from 1 to 256
  in Settings. Limit errors report the actual session/reservation count and
  maximum instead of incorrectly blaming pending confirmations.
- **Selecting text in a full-screen CLI now scrolls when you drag past the
  edge.** CLIs that draw on the alternate screen (such as Claude Code in its
  full-screen mode) keep their history themselves, so dragging a selection
  below the bottom or above the top of the terminal used to stop at the edge.
  The terminal now asks the CLI to scroll one step at a time while the pointer
  stays past the edge, and keeps the lines that scroll out of view. Copy, the
  right-click menu and "Add to input" include those lines, and a label at the
  edge of the terminal shows how many lines the selection continues beyond the
  screen. If the screen changes in a way that cannot be followed, the
  selection is cleared with a notice instead of copying text with gaps.
- **File paths can now be saved to the work memo from the path menu.** The
  menu that opens on a path in the terminal, chat, Files tree and elsewhere has
  a new "Save to work memo" item. It adds the full path as a memo, grouped under
  the project of the session the path came from, and says so in a short notice
  without opening the memo drawer. If the same path is already an unfinished
  memo, nothing is added and the notice says it is already there.
- **Tabs and the work memo can now open in their own window.** Right-click a
  tab (Chat, Files, Git, Review, History, Approvals, Subagents, Multi) or the
  work memo button and choose "Open in new window", so the view can stay on
  another monitor. It opens as a separate browser window rather than a new
  tab, so it can be dragged to another monitor right away; if the browser
  blocks the pop-up, a message explains how to allow it. Session-specific
  views follow the session selected in the main window by default, and can be
  pinned to the current session instead.
  The detached window does not resize the terminal or repeat notification
  sounds, and actions that need the main window (opening a session, the new
  session panel) are handed back to it.
- **File previews can now open in their own window.** The file preview dialog
  has a new 🗗 button, and the path menu has "Open in new window". Both open
  the file in a separate browser window that you can move to another monitor.
  Opening another file later reuses that window and only swaps its content,
  so the window stays where you put it. A window in edit mode keeps its edits
  and does not switch.
- **Images can now be pasted into the work memo.** Press Ctrl+V or drop an
  image file on the memo input to attach screenshots (PNG, JPEG, GIF, WebP;
  up to 10 per memo, 10 MB each), and a memo can be saved with images only.
  Saved memos show thumbnails that enlarge on click. The images are kept in
  `~/.many-ai-cli/memo-images/`, separate from session attachments, so log
  and attachment cleanup never removes them; they are deleted together with
  their memo, and images pasted but never added to a memo are removed when the
  Hub starts at least a day later. New images are refused once the folder reaches 500 MB.
- **Empty Multi-pane slots can now be removed in one click.** A slot that sits
  in a row (or column) with no view in it shows a "Remove this row" (or
  "Remove this column") button. It shrinks the layout, for example from 2×2 to
  2×1, and never removes a row or column that still holds a view.
- **Usage for a profile whose login cannot be confirmed is now marked as not
  current.** The last retrieved values are kept, and the Usage panel and the
  active session's Usage row show that they may be out of date, with the time
  they were last retrieved.
- **Codex subscription usage can now be refreshed manually for each profile.**
  The Hub reads ChatGPT limits through that profile's Codex App Server login,
  shows the check time, and keeps the previous values if the check fails.
- **The active session now shows its subscription Usage beside attachments.**
  The compact meter keeps the existing attachment bar height, moves pending
  thumbnails above it, and refreshes the selected profile through the existing
  Usage source. Raw log and folder controls remain at the right edge.
- **The active session Usage row now shows all available limit windows.**
  Claude and Codex show both short and long limits when available, while Grok
  shows its weekly limit. The file drop area is narrower to make room.
- **Arrange Hub tabs and session cards in flexible panes.** Drag a tab or card
  onto the current view to open a two-pane layout, or onto a Multi pane to
  replace just that pane. Pane handles move or swap views, while the close
  control removes a placement without ending its session. Browser-local layouts
  are saved separately for all sessions and each open project. Touch devices
  can choose a destination from a menu and switch visible panes on small screens.
- **Saved routines are shared by the PC and phone connected to the same Hub.**
  Review an instruction before starting it in a new session, or schedule it
  daily/on weekdays with an explicit time zone. Run history retains each run's
  instruction and received result; routine completion notifications reopen that
  run. Overlapping runs and duplicate submissions are suppressed. Schedules
  missed while the Hub is unavailable are recorded as skipped.
- **Mobile sessions offer an explicit CLI / Chat switch.** The choice and reading
  position are retained separately for desktop and mobile in each browser.
- **Notification sound has a 0–100 volume slider**, independent of system volume.
  It applies to the default beep, custom sounds and test playback. Zero mutes
  the sound; 100 preserves the previous level. The setting is saved per browser.
- **The letters and color of each AI's icon can now be changed in Settings → AI CLI integrations.**
  Open an AI's edit dialog and use the new **Icon** fields (1–2 letters, and a
  color). Saving changes that AI's icon everywhere at once (session cards,
  sidebar, status bar, chat, Usage) without reloading, and it stays after a
  reload. Leave a field empty to keep the shipped default; **Reset to
  distributed default** restores it. The shape stays fixed, and the color must
  be `#RRGGBB`.
- **An AI's icon can also be a picture (PNG, JPEG, GIF or WebP, up to 512 KB).**
  In the same **Icon** section, choose an image and save: it replaces the letters
  everywhere at once, cut to the icon's shape with the colored ring kept, and
  **Remove the image** brings the letters back. SVG is refused because it can
  carry script. The picture is stored as
  `~/.many-ai-cli/provider_icons/<id>.bin`, and is deleted together with a
  custom AI or when a built-in AI is reset to its distributed default.
- **The active session's Usage row now shows the AI's icon before its name.**
  It is the same icon as on the session card, and the name now uses the same
  spelling as the card (for example "Grok Build"). On narrow widths the name is
  shortened with an ellipsis while the icon stays visible.
- **The handoff session list now shows when each session started (and ended),
  its branch, and its predecessor/successor link.** Rows display a relative
  "N minutes/hours/days ago" time, an abbreviated branch name, and a clickable
  "↪ #N" chip for the predecessor (if this session continued from a handoff)
  and the successor (if one was launched from it) — clicking either jumps
  straight to that session's preview. The model shows as a tooltip on the
  provider name, and search now also matches the branch name.
- **A personal memo drawer sits next to New Session.** Click the note icon to
  jot next-step reminders, grouped by project with the active session's
  project listed first; each memo can be checked off, edited in place, or
  launched directly into a new session carrying its text as the initial
  prompt. Paths written in a memo open in the existing file preview. Small
  badges on the button and on matching session cards show each project's
  open memo count.
- **The Hub log says why the Hub stopped.** The Rust Hub writes
  `MANY-AI-CLI stopping reason=...` when it begins to stop and adds the same
  reason to the final `MANY-AI-CLI stopped` line: `stop_command`
  (`many-ai-cli stop` or the tray), `web_ui` (the ⏻ button),
  `stale_binary_restart` (automatic restart after a rebuild), `launcher`,
  `signal` (Ctrl+C), `server_error`, or `api_unspecified` for a
  `/api/shutdown` request that did not name its sender. Previously the log
  ended with only the process ID, so an unexpected stop could not be traced.
- **A leftover `.git/index.lock` is shown, and can be removed with one
  button.** When a session ends while its `git commit` / `git add` is still
  working, or the Hub stops a writing `git` (commit, pull, worktree cleanup) at
  its time limit, the Hub looks at that repository 3 seconds later. A lock still
  there and written after the work started appears in a notice at the bottom
  right; until it goes, `git add` / `git commit` there fails with "File
  exists". Nothing is removed on its own. "Remove lock" removes it only if it
  has not changed since it was listed and no `git` process is working in that
  repository; otherwise the notice says why it was kept. On macOS the lock is
  listed but always kept, because running `git` processes cannot be checked
  there yet.

### Changed

- **The header strip is gone on desktop.** On a wide, mouse-driven screen the
  logo, the inbox / New Session / `⋯` buttons now sit in one row at the top of
  the sidebar, and the running / per-LLM counts (plus reconnect and microphone
  state) sit next to the Settings button, so the terminal gets the 28 px back.
  Narrow and touch layouts keep the header, and detached windows are unchanged.
- **The Docker files are removed from the repository.** `deploy/docker/` (the
  Dockerfile, compose files, per-user examples and the update script), its
  input-pin check and the Docker workflow notice are gone, together with the
  two Docker operation manuals and the Docker recipes in the README. Official
  Docker images were already unsupported for v0.10.0; to run a remote Hub, use
  the Linux binary over SSH. The old files stay in the Git history.
- **The "At launch: …" permission mode moved from the session card to the top
  header.** It no longer takes room from the session name in the sidebar; it
  now sits in the header next to the model and effort badges of the session you
  have open. It is still the value the session was started with, not a live one,
  and a full-allow ("bypass") launch is shown in a warning colour.
- **The terminal is about two lines taller on a desktop screen.** With a mouse
  on a window 721px or wider, the top header is 28px instead of 44px (the name
  and icon are smaller; nothing moved), the tab row is 32px instead of 36px,
  and the spacing around the progress band and the input box is 16px tighter,
  36px in total. Phone-width and touch screens are unchanged.

- **Conversation text is no longer stored in the SQLite history.** What you type
  and what the AI prints used to be saved (after pattern-based masking, which
  cannot catch a password written as plain text), so a secret could stay in the
  database. Only session start/end, attachment names, card settings (title,
  tags, pin, color, note, archive), parent/child links and the approval ledger
  are kept; the first start after the update deletes the conversation text
  already stored. Session search now finds attachment names only, and the
  history view of a session that is not Claude or Codex has no text to show
  (Claude and Codex keep using their own transcripts). A remote client can no
  longer open a file just because the chat mentioned its path; a path written
  in a memo still works.
- **The session raw log (`.log`) masks secrets before writing.** Tokens, private
  key blocks and `user:password@` URLs are masked, including ones split across
  reads and ones that cross the 64 KiB point where a line without a newline is
  written anyway. The headless run log is masked too. Plain-text passwords are
  still not recognized, which is why session logging stays opt-in.
- **Card titles, notes and summaries are masked before they are stored in the
  SQLite history.** Known token shapes in what you type there are replaced with
  `***`; the text itself is otherwise kept as you wrote it.
- **Approval choices and the chosen answer are masked before they are stored.**
  A choice such as "don't ask again for" a command could carry a token into the
  approval ledger; the question and context already were masked, and the
  choices and answer now are too, including rows saved by earlier versions.
- **The Session log setting now says what it really does.** Its description
  (English, Japanese, Vietnamese), `doctor` and the README state that only the
  `.log` is written, that a plain-text password cannot be recognized, and that
  the raw logs each AI CLI keeps for itself are not affected by the setting.
- **The structured session history (`.jsonl`) is no longer written.** The `.log`
  is the only per-session file now. Files from older versions stay until the
  retention sweep removes them, and `log-clean` still reads them.

- Official Docker images, container builds and automatic updates are excluded
  from v0.10.0 support and its release gate. Automatic image publishing is stopped
  while the current container build has a known failure. Existing images and
  recipes are retained as historical references without an update guarantee.
  Linux binaries and SSH remote operation remain in the v0.10.0 release scope.
- **Development moved to the Rust version.** The `develop` branch now carries the
  Rust implementation as the main line. The Go sources moved to `go/` unchanged
  and are no longer built or tested; `make build` builds the Rust binaries.
  Releases up to v0.9.0 were built from the Go version; v0.10.0 is the first
  release built from the Rust version.
- The first screen shown while no session is open (both the getting-started
  guide and the guide shown when no AI CLI is found) now has the app icon above
  its heading, and the getting-started title spells the product name as
  MANY-AI-CLI in English, Japanese and Vietnamese.
- On Windows, session cards count changed files and lines again only after a
  file in the repository changes (2 seconds after the first change), and at
  least once a minute in case a change notification was lost. Counts are no
  longer taken with `git status` and `git diff-index` on every refresh, and
  sessions in the same repository share one count. Changes inside `.git` other
  than the index, HEAD and refs, and changes under paths Git ignores (such as
  build output), do not trigger a count. While a session that has not ended
  works in a repository, its folder and the folders above it cannot be renamed,
  the same as with the session's own working directory; the Hub lets go of the
  folder as soon as the last such session ends. macOS and Linux are unchanged.
- While no browser is connected to the Hub, session cards are not refreshed, so
  the Hub starts no `git` for their branch name and change counts. When a
  browser connects again, every session is counted once right away.
- Work memo rows are now a single compact line with an explicit edit (✎) button; clicking a text memo also starts editing.
- **Daily local Rust builds use the repair worktree, including uncommitted Web
  and Rust changes.** The local build helper no longer fetches an older trial copy
  by default. Explicit source or branch selection remains available for candidate checks.
- **The Settings, Usage and Hub buttons moved from the top-right header to a footer fixed at the bottom of the left panel.** Usage and Hub menus now open upward. The footer is hidden at 720 px and below (use the drawer buttons as before) and in detached windows. <!-- doxguard: allow panel -->
- **Settings is now a full-screen screen with a left nav and a right pane, and the Basic/All switch is gone.** Pick one of the 24 items in the nav (grouped as General / Connections & plans / Input / Approvals & notifications / Maintenance, with current values and a search box) and only that item shows on the right. Close it with the Close button or Esc; at 720 px and below it becomes a list screen followed by a detail screen with a Back button. The last selected item is remembered.
- **The header's Usage button now shows a single gauge icon** instead of a row of nine AI-colored icons, so the button stays narrow and does not grow as AIs are added. It keeps a translated accessible name and tooltip at narrow widths.
- **The sidebar's new-session control is now a compact 32×32 px plus icon**, matching the neighboring icon buttons while retaining its translated accessible name and tooltip.
- **Chat shows user messages and AI replies by default.** Tool-only records and
  progress details stay hidden until “Show tool and progress details” is enabled;
  Codex reply text remains visible even when its transcript phase is unclassified.
- **Prompt templates are available on phones and refreshed across devices.**
  Unrelated settings saves preserve the shared list, and concurrent template
  edits require an explicit conflict resolution instead of silently overwriting
  the other device's changes.
- **AI explanations outside approval prompts are now asked to stay plain text
  too.** The approval rules many-ai-cli writes for each CLI (now version 25)
  already told it not to use tables, horizontal rules or leading bullets in the
  preamble of an approval prompt, because the dashboard shows Markdown symbols
  as-is. The same now
  applies to ordinary explanations outside the markers: no bold, headings,
  leading symbols or tables (`internal/wrapper/approval_rules.go`).
- **Status bar moved under the terminal input.** The token/cost status bar now sits
  at the bottom of the terminal column (under the Paste / drop row) instead of
  spanning the whole window, and no longer repeats the session number, state,
  provider/model and effort that the header above the terminal already shows. On
  phones (720 px and below) it stays hidden and only shows a one-line warning above
  the input when context, compaction or the rate limit is close to its limit. The
  settings panel no longer lists the "AI / model" and "effort / thinking" segments, <!-- doxguard: allow panel -->
  which now appear only in the details opened from the "…" button.

### Removed
- **The Whisper voice engine is removed.** The local whisper.cpp server, its
  managed install, and the `/api/voice/transcribe` and `/api/whisper*` routes
  are gone. Voice input now uses the browser's built-in recognition only, and
  Settings → Voice offers `OFF` or `Browser`. If you used Whisper, a leftover
  `~/.many-ai-cli/whisper/` is reported by `many-ai-cli doctor` and removed by
  `many-ai-cli uninstall`; `voice.whisper.*` keys in `config.yaml` are ignored.
- **The NVIDIA NIM route and the Jev rating are removed.** Settings no longer
  has the "NVIDIA NIM for OpenCode" and "Jev evaluation" sections, the model
  picker no longer lists an NVIDIA NIM group, and the `/api/nvidia-nim*` and
  `/api/jev/evaluate` routes are gone. The Hub makes no request to NVIDIA or
  TypeSafe any more. An existing `nvidia_nim` key in `config.yaml` is ignored,
  and a key saved earlier stays in `~/.many-ai-cli/secrets/nvidia_api_key`
  until you delete the file yourself.

- **Official AI CLI catalog import.** The Hub no longer serves
  `/api/provider-distributions/*`, and the note about it under
  Settings → AI CLI integrations is gone. The import never worked in a release:
  no signing keys were configured, so checking and accepting a catalog always
  returned 503. Your own provider definitions and their history are unchanged.
- **The "Attach to grid" option in New Session.** It was always disabled; the
  "Hub tab" and "Detached window" choices remain.
- **README descriptions of `hub.open_browser`.** The setting has never had an
  effect (only `serve --open` opens the browser). An existing value in
  `config.yaml` is still accepted and ignored.

### Security

- **Git settings in a folder you open no longer run programs while the Hub
  looks at it.** A folder's own `.git/config` (an unpacked archive, a shared
  folder, a file an AI CLI wrote) could name a hook (`hook.<name>.command`) or
  a filter driver (`filter.<name>.clean` with `.gitattributes`), and the Git
  the Hub runs on its own ran them with your permissions: the filter as soon
  as the dashboard showed the session, the hook at your first input. The
  Hub's own Git (branch and change counts, turn snapshots, the Review and Git
  views, session worktrees) now asks Git for those names first and switches
  each one off; if the names cannot be read, that Git command does not run.
  What you do yourself in the Git view (commit, fetch, pull, push) still runs
  with the repository's hooks and filters. In a repository that uses a filter
  such as Git LFS, the Hub's change counts and turn diffs now compare the
  files as they are on disk, so they can differ from `git status`.
- **Closing a session no longer fetches.** With
  `user_prefs.spawn.worktree_cleanup: delete`, closing a worktree session (and
  each Hub start) fetched the parent repository's upstream to see whether the
  branch was merged, and a fetch runs what the repository's config names (the
  remote's transport and upload-pack command, hooks on the updated refs).
  Cleanup now judges against the upstream as it was last fetched. After a
  merge on the remote, fetch from the Git view or your own Git, and the
  worktree is removed at the next check; until then it stays.
- **Auto-approval, batch approval and "add to auto-approval" act only on a
  shell command the Hub has confirmed.** Three ways an approval could be
  answered without you seeing what ran are closed:
  - *The hidden part of a command was not judged.* The Hub hides secret-looking
    values (`token=…`, `password=…`, `Bearer …`, known key prefixes) before it
    shows a command, and it also judged the command after hiding them. Text
    placed where the value goes, such as a pipe into another program or a
    `$(…)`, was therefore shown as `[REDACTED]` and never looked at: the
    command could be LOW, match a rule, share a batch with a different
    command, and be saved as a rule that matched any value. The risk is now
    judged before anything is hidden, and a command with a hidden part is never
    LOW.
  - *Some shell syntax made two commands look like one.* A quote the Hub
    counted differently from the shell (`$'…\'…'`, a `#` comment holding a
    quote), or a PowerShell `( … )` in an argument, let a second command sit
    behind a LOW first one. LOW is now given only to text made of constructs
    the Hub can split the way the shell does; a line break, `#`, `( ) { }`,
    `$'`, `$"`, `${`, a backslash before a quote, or an unclosed quote makes
    it MID. A rule never matches a command of several lines.
  - *A line that merely read like a command was taken as the command.* For a
    prompt without Claude Code's `Bash command` heading, the Hub took a line
    such as `Run: …` or `Command: …` from the 12 lines above the options, even
    when the prompt asked about something else (creating a file, a fetch, an
    MCP tool) and the line was the AI's own text. Such a prompt is now never
    LOW, and rules and batch approval do not act on it.

  What changes for you: auto-approval and batch approval now work for Claude
  Code's Bash prompts only (the command is checked against Claude Code's own
  record of the call). Prompts of the other CLIs, and commands that contain a
  secret-looking value, parentheses, braces, a comment or several lines, wait
  for you; you can still answer them from the dashboard or a notification.
- **Text the Hub types on its own no longer answers an approval prompt.**
  When the Hub types into an AI session by itself, it pastes the text and
  presses Enter. If the session was showing an approval prompt at that moment,
  the Enter answered the prompt for you. Relay reminders and conductor notices
  were already held back while a prompt was open; these were not, and now are:
  - the notice a parent gets when a child's launch instructions could not be
    delivered (held, and typed once the parent has moved on);
  - the request for a handoff note and the request for a turn summary (typed
    once the prompt is gone; a note request that cannot be typed within a
    minute is reported as "not written");
  - the request for an AI-written commit message from the Git view (refused
    with a message while the session waits on an approval);
  - `many-ai-cli orchestrate send` and the `inject` API (refused with HTTP 409
    `session_waiting_approval`, or `session_not_ready` while the session is
    starting, reconnecting or has queued input; nothing is typed, and the
    caller sends again later). An `inject` with `interrupt` no longer sends
    its ESC to a prompt either.

  Two cases where the Hub did not notice the prompt are closed as well. After
  you answered a Claude Code Bash prompt from the Hub, a second command whose
  first line was the same (a heredoc `git commit -m "$(cat <<'EOF'`, for
  example) was taken for the prompt you had just answered: no approval card
  appeared, and the session did not count as waiting. Every line of the command
  now tells two prompts apart. And a prompt that is on the screen now holds
  the Hub's own typing back even when no approval card was opened for it.
- **A relay can no longer skip the PIN.** With a PIN set, a connection counts
  as local only when it proves it: the dashboard the Hub opened itself carries
  a cookie it got with its launch code, and the many-ai-cli commands on this
  machine (and the usage relay and `orchestrate` inside sessions) send a proof
  made from the private config. The launcher fetches the remote proof over
  SSH. Everything else, including a hand-typed `127.0.0.1` address and
  connections through socat, a reverse proxy or `ssh -L`, is asked for the PIN.
  Before, the Hub judged by the Host and proxy headers, which a relay passes
  through unchanged.
- **The token is no longer kept in a cookie.** A browser sends a 127.0.0.1
  cookie to every port on 127.0.0.1, so another program listening there could
  receive it. The dashboard now sends the token in a header and in the first
  WebSocket message only. Images, video, audio and downloads, which cannot
  carry a header, use a read-only ticket that works only for those reads, lasts
  12 hours and ends when the token is rotated. The dashboard page itself is
  served without the token; a browser that holds no token is told how to sign
  in. A token cookie left by an earlier version is deleted.
- **The browser is opened with a one-time code, not the token.** When the
  Hub, the CLI, the tray or the launcher opens the dashboard, the browser's
  command line (which other users of a Linux or macOS machine can read)
  carries a code that works once, for one minute, and only for a connection
  opened by the Hub's own OS user. The dashboard trades it for the token on
  the sign-in page and removes it from the address bar. The launcher's own
  settings screen still opens with its own token.
- **What the launcher hands to the browser is of no use to another user of the
  machine.** Two things another OS user of the machine the launcher runs on
  could take from the browser's command line are closed:
  - *The one-time code of a Hub behind SSH.* With `many-ai-cli connect
    --profile`, `many-ai-cli-launcher -profile` or `-last` and an SSH profile,
    the code went on the browser's command line. A Hub behind an SSH forward
    cannot tell who connected to the local end of the forward, so another user
    could use the code first and receive the remote Hub's token. The launcher
    now starts the browser on a one-time page of its own, answers that page
    only for a connection opened by the launcher's OS user, and sends the
    browser on to the Hub from there; the code is asked for when the browser
    arrives and never appears on a command line. If the browser does not ask
    for the page within 30 seconds, the launcher says so and the connection
    stays up; run the command again to open the dashboard.
  - *The token of the launcher's settings screen.* It is still in the address
    the browser is started with, but the screen now answers only connections
    opened by the launcher's OS user. Anyone else who has the address gets
    `403` for the page and for every request, so they can no longer rewrite
    profiles (and so run commands over your SSH) or read the address of a
    connected Hub.

  Where the launcher cannot find out who opened a connection (an OS other than
  Windows, Linux and macOS, or a browser that reaches the launcher through
  another user's process), the page and the settings screen answer nobody.
- **On the computer the Hub runs on, the browser keeps the sign-in only until
  the tab is closed.** The dashboard kept the Hub token in the browser's
  storage for `http://127.0.0.1:<port>`, so that a bookmark could open it
  again. A browser keeps that storage per address, port included, and does not
  know who answers there: while the Hub was stopped, or after it started on
  another port because its own was taken, another user of the same computer
  could listen on the port, and a page they served could read the token. A
  desktop browser on `127.0.0.1` / `localhost` now keeps the token and the
  read-only ticket in the tab only, and the service worker keeps no token
  there.
  - Reloading, and reconnecting after the Hub restarts, work as before, and so
    do the windows the dashboard opens itself. A new tab, a bookmark or the
    installed app shows "not signed in": open the dashboard from many-ai-cli
    (or the tray), which hands the token over with a one-time code each time.
  - A token an earlier version left in the browser is moved into the tab and
    deleted the first time the updated dashboard opens.
  - Phones and tablets (including a phone that opens its own `127.0.0.1`
    through an SSH forward), and addresses other than `127.0.0.1`, keep the
    sign-in as before, so the home-screen app still opens.
  - What remains: a tab that is still open holds the token, so reloading that
    tab while another program answers on the port still hands it over.
  - A Hub that could not have its configured port now says so when it starts
    (in its terminal and in the log): the old address reaches whoever holds
    that port.
- **The cookie that lets a browser the Hub opened skip the PIN ends when it
  should.** A browser sends a `127.0.0.1` cookie to every port, and this one
  was valid for 30 days on its signature alone: logging out and changing the
  PIN did not end it. It now counts only while the Hub remembers handing it
  out, to a browser that looks the same, for 7 days. Logging out, changing or
  clearing the PIN, revoking all access and restarting the Hub each end it.
  With a PIN set, a tab left open across a Hub restart is asked for the PIN
  (or open the dashboard again from many-ai-cli).
- **"Open in terminal" starts the terminal only on a folder that exists, and
  looks at nothing on another machine.** The path comes from a link: text an
  AI CLI printed, a file name, a link in a Markdown file.
  - The text was handed to the terminal app as it was. A folder name that did
    not exist could carry a `;`, which Windows Terminal (when set as
    `terminal_app`) reads as the start of another command; a path to a file
    (a work-memo path without an extension counts as a folder) could reach the
    macOS or Linux terminal app, which may run it. The Hub now resolves the
    path and starts the terminal on an existing folder only: the folder
    itself, or the folder of an existing file. A name that does not exist
    answers "folder not found". A configured Windows Terminal (`wt`,
    `wt.exe`, `WindowsTerminal.exe`) gets the folder as `-d` with each `;`
    escaped, like the default one.
  - On Windows, a link spelled `\\host\share\…` made the Hub look the path up,
    and Windows connected to that host to do so (which can hand over a
    challenge-response of your sign-in). Such a spelling is now refused before
    anything looks at it. A folder on a network share can therefore no longer
    be opened in a terminal from the dashboard, as with "Open folder".
- **A connection from another machine cannot register itself as a session.**
  The sockets of running sessions are kept when access is revoked, so that
  work goes on. Someone who held the token (and a PIN session) remotely could
  open such a socket, and it stayed after "Revoke all access", a PIN change
  and logout: a session of theirs in your list, receiving what you typed into
  it. A session socket is now taken only from this machine (with a PIN set,
  only with the proof many-ai-cli makes from the private config).
- **Request bodies have a size that fits and a time limit.** The request that
  trades a launch code is read before any credential is checked; it accepted
  up to 1 MiB with no time limit, so anyone who could reach the port could
  hold connections and memory. It now takes 1 KiB within 10 seconds, and a
  request from another machine is answered before its body is read. Every
  other request body must arrive within 30 seconds (10 minutes for uploads);
  a body that takes longer gets `408`.
- **The progress board (`board.json`) hands its key and a plan's title to
  less.** Two things the Hub sent on its own are narrowed:
  - *The key of a board on this machine.* With a board address of
    `http://127.0.0.1…` (or `localhost`, `[::1]`), the Hub sent the board's
    write key to whoever listened on that port; while the board server was
    stopped, another user of the machine could take the port and receive the
    key within a minute. The Hub now sends it only when every listener on the
    port belongs to your own OS user, does not read the key file otherwise,
    and never sends such a request through a proxy. A board server that runs
    as a different OS user on the same machine is therefore no longer written
    to; use an `https` address for it.
  - *The title of a plan.* A summary that names a plan file (`計画: <path>`)
    makes the Hub read that file's first heading as the title of a new board
    item. A link in the repository named like a plan could lead to
    any file on the machine, whose first `#` line was then sent to the board.
    The title is now read only from a Markdown file that is really inside the
    repository once links are resolved.
- **Release keys wait for the owner's approval.** The npm and Homebrew/winget
  publishing jobs use the `release` environment, so the keys they need are
  handed over only after the owner approves the run (one approval covers
  both).
- **npm packages are published without a stored npm key.** The release
  publishes to npm through npm's Trusted Publishing, which accepts only this
  repository's release workflow running in the approved `release` environment.
  There is no long-lived npm key left to leak or to expire. The workflow only
  stages each version; it goes live when the owner approves it on npmjs.com
  with two-factor authentication.
- **The CLI sends the Hub token only to a Hub that runs as you.** Before
  `status`, `stop`, a wrapped session, the usage relay, `orchestrate`, the
  tray and the launcher send the token to a 127.0.0.1 port, they ask the
  system whether that port's listener (for a wrapped session: the far end of
  the connection itself) belongs to your OS user. On a shared machine another
  user who took the port first no longer receives the token, the terminal
  output or a way to type into your session. The Hub's own startup check also
  reads its `/api/info` answer only up to 1 MiB.
- **You are told when wrong PINs lock PIN entry.** When five wrong PINs in a
  row lock one source, or many wrong PINs lock PIN entry for everyone, the
  security notification (ntfy and push) says where the attempts came from and
  for how long entry is locked. A right PIN on the attempt that reaches the
  limit leaves no lock, so it sends nothing.
- **The ntfy settings now say what the approval buttons can do.** Approve and
  Reject in an ntfy approval notification answer without the Hub token or PIN
  for 120 seconds, so the settings screen tells you not to let others see your
  notifications, and that an http destination gets only the Open button.
- **A repository can no longer loosen a bounded Claude child's sandbox.**
  Claude Code adds a project's own sandbox lists to the session's, so a
  `.claude/settings.json` in the repository could let the child's commands
  skip the sandbox, write outside the folder or reach the network. When the
  project settings between the working folder and its Git root widen the
  sandbox, the bounded Claude child is not started and the reason is shown.
- **A bounded OpenCode child is shown as full access.** OpenCode's unattended
  mode runs any command its deny rules do not name, so asking for `bounded`
  now starts it as `full` and the confirmation dialog says so, as for Grok and
  Cursor Agent.
- **CI and release builds use Bun 1.4.4.** Bun 1.3.14 was affected by three
  advisories fixed in 1.4.4, including the brotli decoder flaw that CISA lists
  as known exploited (CVE-2026-111497). The release jobs run `bun install` with
  Bun before building the web assets embedded in every binary, so the pinned
  version, the toolchain checks and the README toolchain table move to 1.4.4.
  `web/bun.lock` is unchanged.
- **Approvals are decided on the whole Bash command.** Claude shows a Bash
  permission as a heading, the command and its description, and many-ai-cli
  read only the first line under the heading. A second line was never
  classified, so an automatic rule written for the first line, "Approve all"
  or a one-tap link could approve it. The Hub now takes the exact command from
  Claude's transcript, which Claude writes before showing the prompt, and
  classifies and matches all of it. When the command cannot be confirmed, its
  risk shows at least as medium and only an answer on the prompt itself
  approves it.
- **`git difftool` is never low risk.** Treating `git diff` as a prefix also
  rated `git difftool -x <program>` as low; low-risk prefixes now end at a word
  boundary (so `lsof` and `dirname` are no longer low either), and
  `git difftool` always needs a person's confirmation.
- **Relay and orchestration text never answers a waiting prompt.** With a relay
  role set to Attended, a child that waited on an approval with no output for
  the idle threshold could get the relay reminder, whose Enter selects the
  focused "Yes"; relay instructions and notices to the session that started a
  relay or to a conductor were typed the same way. These texts are now typed
  only while the session waits on nothing. Otherwise they are held and typed
  once it can take them, and an approval opening between the pasted text and
  its Enter stops the Enter. Time spent waiting on an approval no longer counts
  toward the reminder or the child timeout. A held relay instruction is kept in
  the relay record, so it survives a Hub restart.
- **Opening a folder no longer runs programs its `.git` names.** A folder you
  open may hold a `.git` someone else wrote (an unpacked archive, a shared
  folder). The Git that many-ai-cli runs on its own there (the branch and
  change count, turn snapshots, the Review and Git tabs, `doctor`) followed
  that repository's config, so its fsmonitor hook, hooks such as
  `post-index-change`, and diff or textconv drivers could run as you, without
  any action. It now runs with the fsmonitor and hooks off, without external
  diff or textconv, and without signature checks in `log`. Worktrees that
  many-ai-cli creates for a session no longer run the repository's
  `post-checkout` hook either. Commit, fetch, pull and push from the Git tab are
  your own actions and still run the repository's hooks, such as pre-commit.
  Filter drivers (`filter.<name>.clean`) are not covered yet.
- **"Open with default app" opens documents, media and text only.** A path in
  an AI's output or in a Markdown link could name a script, written so that it
  passed the check of executable types (`notes.bat\x\..`) or of a type that
  check did not list (`.sh`, `.jar`, `.chm`), and the operating system ran it
  through the file's association. The path is now resolved once and the type
  is judged on the resolved name, which is also what is opened: PDF, Office
  documents that cannot hold macros, images, audio, video, and the text and
  source files the Hub can preview open in their app; any other file is
  selected in its folder instead, with a notice. Spellings that Windows
  rewrites before opening (a trailing dot or space, `name:stream`, a final `.`
  or `..`) and network or device paths (`\\server\share`) are refused. "Open
  folder" hands the system an existing folder only, and on macOS a folder that
  can be an application (`Name.app`) is only selected in Finder.
- **"Open in terminal" keeps a `;` in the folder name.** Windows Terminal reads
  a `;` as the start of another command even inside the folder argument, so a
  folder named `build;<command>` could start that command in a new tab. Each
  `;` is now escaped as Windows Terminal expects. Explorer's command line uses
  commas as separators, so folder paths are now passed to it in quotes.
- **A provider that is not installed no longer runs a file of its name from the
  project folder.** When a provider's command was not found on PATH, its bare
  name was passed on, and Windows looks for such a name in the session's
  folder first, so a repository carrying a file named `claude` (no extension
  needed) ran it as you when you started that provider there. A command that
  cannot be found is now an error on every OS, including custom providers and
  `copilot` when neither `copilot` nor `gh` is found: the session ends with
  "not found in PATH" as before, and nothing from the folder starts.
- **The Hub token is no longer written into the status line and usage hook
  commands.** The Claude Code status line and the Codex Stop hook that
  many-ai-cli sets up started with `MANY_AI_CLI_HUB_TOKEN=<token>`, and the AI
  CLI runs them through a shell, whose command line other users of the same
  Linux or macOS machine may read in the process list. The token now stays in
  the environment the AI CLI inherits from many-ai-cli, which the usage relay
  already read first. A Codex started outside many-ai-cli while the hook is in
  place no longer reports its usage to a many-ai-cli session. Hooks written by
  earlier versions are still recognized and replaced.
- **Another HTTPS port of the Hub's machine name is no longer trusted.** With
  remote access on (the machine name in `allowed_hosts`, as the mobile
  connection wizard sets it up), the Hub took any `https://` page on that name
  as its own dashboard, whatever its port. A script on another HTTPS service of
  the same machine could then open the dashboard's WebSocket with your cookies
  and type into sessions. An https origin must now match the host and port the
  request was sent to; `tailscale serve` keeps working as before.
- **The npm command starts the platform executable only from its own
  installation.** The `many-ai-cli` command installed with npm, pnpm or bun
  found the platform package the way Node finds modules, which goes on to every
  `node_modules` folder up to the drive root and to `NODE_PATH`. When the
  platform package was missing or incomplete (optional dependencies turned off,
  a failed download, an antivirus quarantine), it started a
  `C:\node_modules\many-ai-cli-windows-x64\bin\many-ai-cli.exe` that another
  user of the same Windows machine can create. It now looks only inside the
  installation that holds the command, checks that the package's name and
  version match, and otherwise stops with the "not installed" message as
  before, now naming what it found. A platform package supplied through
  `NODE_PATH` or a `node_modules` folder above the installation is no longer
  used.
- **The file view no longer reaches out to network shares.** The file
  content, image, download and list requests resolved any absolute path before
  checking where it was, including `\\server\share` and `//server/share`, and
  on Windows resolving such a path makes the system sign in to that server with
  your account. A web page you visited, or an image in Markdown you previewed in
  the Hub, could send that request. Network share and device paths are now
  refused before anything is opened; local paths, including the `\\?\C:\`
  spelling, work as before.
- **ntfy approval buttons are sent only to an https ntfy server.** The
  Approve and Reject buttons in an ntfy notification answer the prompt without
  the Hub token or PIN for 120 seconds, and they were sent to `http` ntfy
  servers too, where anyone on the network path could read or swap them. With
  an `http` server the notification now carries only Open. Notifications no
  longer follow redirects, which could hand them to another host.
- **Sockets without a token can no longer keep sessions from connecting.**
  Anyone who could reach the Hub's port, including another user of the same
  machine, could hold all 64 places for WebSocket connections that have not
  yet authenticated, reopening each within its 10 seconds, without the token.
  New AI CLI sessions then failed to register, the dashboard could not
  reconnect, and after a Hub restart running sessions could not reattach.
  Connections that present the Hub token when they open (the wrapper now sends
  it in a header; the dashboard sends its token cookie) wait in a separate
  pool that such sockets cannot fill. The token is still checked in the first
  message as before.
- **PIN guessing through a proxy that does not name the user is slowed down.**
  Remote PIN attempts that came through a proxy without a Tailscale user name
  met only the global limit (30 failures, then 60 seconds), about 40,000
  guesses a day. They now share one lock that grows from 60 seconds to 5 and
  30 minutes, the global lock grows the same way, and both start over after an
  hour without attempts.
- **Release signing no longer covers bytes the SBOM tool could change.** Syft
  ran in the job that also wrote the checksum file the release signs, after the
  payload had been checked, so a replaced Syft or installer could swap a ZIP or
  package and still get it signed. Syft now comes from its release tarball
  checked against a pinned SHA-256 and runs in a job of its own; the payload
  digests are recorded before it runs, and the checksum file is written and
  signed only for the recorded payload.
- **The release gate counts only pushes to this repository.** The check that
  validation and scans passed for the tag commit also took pull-request runs,
  which anyone can open at that commit: a fork's run could block a release or
  hide a failed push run. It now judges push runs on `main`, `develop`,
  `release/*`, `hotfix/*` and the tag, and a branch push run must pass as well
  as the tag's own.
- **A worktree is never created through a link in the repository.** A
  repository could commit `.git-worktrees` or `.many-ai-cli` as a link to a
  folder elsewhere; a session started with its own worktree, or a child
  started by a conductor, then checked the repository's files out there,
  without an approval. The worktree folders are now made one level at a time
  below the repository, a link or junction at any of those levels stops the
  worktree, and a repository that tracks `.git-worktrees` gets none. Links
  above the repository folder still work.
- **The board sync reads at most 1 MiB of a reply.** Writing to an MCP board
  read the whole reply into memory, so a board that answered with gigabytes
  (a compromised server, or another program on a loopback port the board was
  not yet using) could exhaust the Hub's memory at each session start, turn
  and end. A reply declared or found to be longer than 1 MiB is now dropped
  with a warning.
- **On Windows the history database stays private in any log folder.** With
  `hub.log_dir` in a folder other users can change (a new folder at the root
  of a data drive gives every signed-in user that right), SQLite created the
  database's `-wal` and `-shm` files with the folder's permissions, so another
  user could read recent history or alter it, and a database file another
  user placed there was used as is. Before SQLite opens them, the database,
  `-wal` and `-shm` now get the same user-only permissions as the database,
  and a file that belongs to another user stops the history from opening.
- **Claude's per-session settings no longer go to the shared temporary
  folder.** The wrapper wrote the status line and delegation files under a
  predictable name in the system temporary folder, so on Linux another user
  could take that name first, or leave any file whose name is not UTF-8, and
  Claude then started without them. They are now written to
  `~/.many-ai-cli/tmp` (user-only) under a name with a random part, and a
  failed look for old files no longer stops the new one.
- **The bounded tier now limits what an allowed command runs.** A bounded
  child could edit a test or a package script and then run it through
  `go test` or `bun run check` from the built-in list, so code the child wrote
  ran with your rights and could do what the list leaves out. On macOS, Linux
  and WSL2 a bounded Claude child now runs its shell commands in Claude Code's
  sandbox: they write only in its working folder and cannot reach the
  network, and Go builds use a build cache of the session's own. On Linux and
  WSL2 the sandbox needs bubblewrap and socat; without them Claude Code
  refuses to start the child. Without a sandbox (Claude on native Windows,
  and Copilot) the built-in list keeps reading, editing, `git add` and
  `git commit`, and the child's Git commands run no repository hooks; Claude
  still runs the read-only forms of `git status`, `git diff` and `git log`,
  and Copilot asks you about anything else. Claude's file tools stay in the
  working folders everywhere.
- **A crafted skill can no longer keep the Hub busy while it reads YAML.**
  The decoder counted each expansion of a YAML merge as one step whatever it
  copied, so a SKILL.md front matter with a long key merged many times took
  seconds to minutes of CPU time each time the slash commands were listed.
  A mapping that merges name is now resolved once, and the budget counts the
  bytes each step copies, so such a file decodes quickly or stops at the
  limit.
- **Default usage links fetched from GitHub are used only when they are https
  URLs.** The settings screen takes the default "usage page" links for each
  provider from this project's `resources/` on GitHub and opens them when you
  click. A value with another scheme (`javascript:`, a custom app scheme,
  `http:`) is now dropped by the Hub and again by the screen, and the built-in
  default is used instead. Links you enter yourself are not affected.
- **The bundled SQLite is updated to a version with the fix for
  RUSTSEC-2026-0459 (CVE-2026-119375).** `rusqlite` goes from 0.40.2 to 0.41.1
  (`libsqlite3-sys` 0.38.2 to 0.39.1). The flaw is in reading a crafted `-wal`
  file placed beside a database the Hub opens; the Hub's databases are created
  by the Hub in its own folder.
- **Release workflow: reruns, release notes and the token check are bound to
  the tag.** A channel rerun (npm, Homebrew, winget) started from a branch ran
  that branch's scripts with the publishing token and npm's signing identity
  once approved; every manual run must now start at the tag, each job checks
  out the tag commit, and the `release` environment accepts only `v*` tags.
  The text of a GitHub Release was passed between jobs as a file that a later
  job could replace; it is now written from the tag's CHANGELOG by the job
  that publishes it. The check of the publishing token's scopes had stopped
  running after the token moved into the `release` environment; it now runs
  inside that environment, right before the token is used.
- **The npm launcher now requires Node.js 22 or later** (`engines.node` was
  `>=18`; Node.js 18 and 20 no longer receive security fixes). CI and the
  release workflow build with Node.js 22.23.5 (2026-11-11) and 24.22.3
  (2026-11-10), the current security releases.

- **A start-failure note no longer copies secrets from the child's screen.**
  When a child session fails to start, the Hub writes the last lines of its
  screen to the orchestration board and to the parent session. A token printed
  there was stored as it appeared; those lines are now masked like the rest of
  the stored text.

- **The re-sign-in page returns only to a path on this Hub.** A signed-out
  browser that still held a valid token could be sent to another site by a link
  such as `http://127.0.0.1:<port>//example.invalid/`. The token was not sent
  (the referrer policy blocks it), and the page now returns to `/` in that case.

- **The security notes in the README now say what the token allows.** It gives
  full control of the Hub, it is passed to every AI CLI the Hub starts, and it
  can appear on process command lines, so the Hub is meant for a machine only
  you use. The notes also say that Git runs in each session's folder.

- **The `crypto-bigint` library behind the Web Push signature is updated to
  0.7.10.** The version we shipped, 0.7.8, had been withdrawn (yanked) from the
  crates.io registry. No security advisory is attached to it; this keeps the
  build on a published version, so the dependency audit now reports no warning.

- **The pre-v1 GHCR container images were deleted (2026-10-25).** All tags of
  `ghcr.io/ishizakahiroshi/many-ai-cli` bundled a Node.js 22 release affected by the
  Brotli decoder vulnerability CVE-2026-111497, and image publishing has stopped,
  so they would never receive the fix. Use the Linux binary instead.

## [0.9.0] - 2026-09-27

### Added
- **The slash-command source URLs for OpenCode and Grok Build can be overridden
  in Settings.** The "Slash command sources" section now lists both providers
  next to the existing five, with their default URLs pre-filled; loading,
  saving, reset and the settings summary cover them like the others.
- **NVIDIA NIM is available as an optional OpenCode-only route.** The Hub
  stores the key without returning it, lists NVIDIA models and tests the key
  through `/v1/models`, while OpenCode connects directly to NVIDIA's Chat
  Completions API. Trial limitations and per-model compatibility caveats are
  documented; no production SLA is promised. This route has not yet been
  exercised against the live NVIDIA API with a real key or a real OpenCode
  session; only unit tests and a static mock render have run.
- **You can now save an edited handoff prompt to the board without starting a
  successor session or spending AI tokens.** The derive dialog keeps AI-written
  and manually saved memos as separate files, lists both paths, and opens a
  recorded memo in the existing read-only Markdown preview when requested.
- **`http://` / `https://` URLs are now clickable wherever the dashboard shows
  text, and every click behaves the same way.** Plain-text and source files in
  the file preview (the "Open in modal" window and the Files tab), code blocks
  in Markdown previews, and the expanded "+N lines" popup now turn URLs into
  links, alongside the terminal, the Chat history and the Grok history that
  already did. Clicking a URL no longer opens it straight away: a small menu,
  the same one file paths use, shows the full address with **Open in browser**
  and **Copy URL**, so you see where a link goes before leaving the dashboard.
  This replaces the browser's confirmation dialog in the Chat and Grok
  histories, and the one-click opening in the terminal and Markdown previews;
  links the CLI prints as OSC 8 hyperlinks use the same menu. Outside the
  terminal, middle-click and right-click on a link still do what the browser
  normally does. URL detection is
  now shared by every view: a URL ends before Japanese text or full-width
  punctuation that follows it without a space (`https://example.com。…`),
  trailing punctuation and unmatched closing brackets are left out, while
  brackets inside the URL (`…/wiki/Foo_(bar)`) are kept. In the terminal, a
  long URL that the CLI split over several lines with its own line breaks is
  joined back into one link. The terminal no longer loads the bundled
  `xterm-addon-web-links`, which has been removed. URLs containing
  non-ASCII characters in the path are linked only up to the first such
  character.
- **The child-session approval dialog can now register the working folder as
  trusted by the child's CLI (Claude Code / Codex).** When the checkbox
  "Register this folder as trusted in <CLI>" is on (the default) and you
  approve, the Hub records trust right before the child starts, so the child
  skips its "do you trust this folder?" prompt and starts on its instructions.
  It writes the entry the CLI itself writes when you answer Yes, for the same
  folder: the repository the working folder belongs to (the main repository
  for a git worktree), or the folder itself outside git — so approving a
  child in a subfolder trusts the whole repository, just as answering Yes in
  the child would. That is `projects.<folder>.hasTrustDialogAccepted` in the
  child's `.claude.json`, or a `[projects.'<folder>']` table with
  `trust_level = "trusted"` appended to the child's Codex `config.toml`.
  Nothing is written when the CLI already has an entry that decides the
  folder, or, for Codex, when the folder, its repository or any folder above
  them is marked untrusted, whatever the letter case. The one entry that is
  changed is a Claude Code entry nobody has answered yet
  (`hasTrustDialogAccepted: false`, the value Claude Code starts every entry
  with): it is set to `true` and its other fields are kept. When the
  repository would be your home folder or a drive root, or the working folder
  is a network (UNC) path, nothing is registered and the child asks on its
  own screen. A conductor AI cannot turn this on through its spawn request;
  only the person approving can. The result is recorded on the orchestration
  board. Relay children and sessions started from the dashboard do not use it.
- **The row of buttons under the input box can be reordered by dragging, the
  same way tabs can.** The send/stop button, mic, palette, quick commands,
  `/ ▾`, and ⌫ move with a drag on desktop browsers (this does not work on
  touch devices). The order is stored per browser and survives a reload.
  Flipping sides with ⇄ mirrors the saved order left-to-right. Settings →
  General → "Input bar button order" can restore the default order.
- **The first-run screen now starts with installing a CLI, and shows which AI
  CLIs this PC already has.** The getting-started steps are now four:
  *Install a CLI* comes first, ahead of starting a session, answering
  approvals and watching sessions in parallel. *Installed on this PC* lists
  each enabled AI CLI with a check mark when the Hub finds it on `PATH`, or
  *Not installed* with a link to the vendor's own install instructions. When
  no AI CLI is found at all, the screen instead lists the command names to
  install (click one to copy it), links them the same way, and has an *I
  installed it — check again* button; New Session likewise marks a CLI that
  is not on `PATH` as *Not found* and will not start it. The links come from
  `resources/install-links/defaults.json` in this repository, fetched by the
  Hub and cached for 24 hours, so a moved page can be fixed without a new
  release; if they cannot be fetched, the list is still shown, just without
  the links. When the screen is wide enough, the steps and the list sit side
  by side; when it is narrow, the steps fold into a *How to use ▸* button
  above the list.
- **The "install status" list — on the first-run screen and in Settings → AI
  CLI integrations — now shows a provider icon per row, and can check CLI
  versions and update them from the Hub.** A **Check versions** button runs
  each CLI's `--version` on demand (never automatically), and shows the
  result and the executable's last-modified date per row. **Update** (per
  row) and **Update all** run together by default and open a confirmation
  dialog first, showing the exact command that will run. Results come back as
  a summary — updated / already latest / failed — plus a per-row reason for
  any failure, a **Retry the failed ones** button that reruns only the failed
  CLIs one at a time, and a **Log** button per run. The bundled 7 providers
  ship with default update commands; Cursor Agent CLI and Command Code
  default to update *off*, since updating can prompt for a re-login the Hub
  cannot answer. Any provider's update command can be changed, or turned on
  for a CLI you added yourself, in Settings → AI CLI integrations → edit →
  *Version and update* (the bundled providers' "restore defaults" resets this
  section along with the rest of that provider). A CLI with a running session
  cannot be updated until the session ends, and starting a new session with a
  CLI is blocked while it is being updated. Update output is written under
  `~/.many-ai-cli/logs/cli-updates/` and swept by the same retention as
  session logs. Codex's own `codex update` self-updates npm- and
  Homebrew-managed installs, but not a VS Code extension-bundled `codex` or a
  Windows Scoop install; Cursor's `cursor-agent` command still works as
  Cursor's own backward-compatible alias for its current `agent` command.
- **You can commit and push straight from the Review tab.** The header now has
  the same Commit all and push buttons as the Git tab, and Commit all opens the
  very same dialog — including Generate and Ask AI — so there is no second set
  of rules to learn. Push still asks for confirmation separately and is never
  run by Commit all.
- **Session cards now show the permission mode a session was started with**,
  for example `At launch: Plan`. The value is what the wrapper actually passed
  to the CLI, so a session started without a permission mode shows nothing
  rather than "unknown". It is the value at launch and not a live one: Claude
  Code's status line payload carries no permission field, so a change made
  inside the CLI afterwards is not reflected here.
- **Optional manual Jev evaluation in Settings.** Enable it in this browser,
  enter only text you choose to send, and press Evaluate. The Hub uses your
  `TYPESAFE_API_KEY` environment variable; TypeSafe usage may be billed.
  Results are displayed only and never alter AI selection or approvals.
- **You can add an AI CLI from the Hub UI.** Open Settings → AI CLI
  integrations, or pick *Add AI CLI* at the end of the New Session provider
  list. The dialog asks for a display name and executable, then Validate and
  Save. A failed check or save keeps what you typed and says why, such as
  which field is invalid. After a save from New
  Session, the new CLI is selected so you can start it without reopening
  Settings. JSON editing is not required. Each provider row also has a
  **Duplicate** button that opens the add form with that row as a starting
  point; the copy is named "<name> (copy)" and gets the id `<id>-copy`.
- **Provider settings now keep a local history and automatic backups.** A
  failed save or a damaged file does not delete the last good revision; the
  broken copy is quarantined. When a save, restore or backup fails because of
  the files themselves rather than what you entered, the message is a short
  fixed sentence and the details, which include file paths, go to `hub.log`.
  You can restore from history in Settings or with `provider backup list`,
  `provider backup verify`, `provider backup
  restore`, `provider reset --distributed`, and `provider recover`. If a
  provider's own settings file is damaged, History says so and offers what to
  restore to, such as the last readable version of your own settings; without
  the UI, use `many-ai-cli provider recover <provider-id> [revision|--list]`.
  Editing a built-in provider saves your changes on top of its built-in
  definition. For now, a field that definition fills in cannot be saved
  empty — the save is refused and the edit dialog names the fields — and
  removing a field you changed from *Advanced (JSON)* counts as emptying it;
  to get the built-in values back, use History → *Reset to distributed
  default*, which resets the whole provider.
- **Official AI CLI catalog import is prepared but stays off.** Hub can
  compare a signed catalog with your overrides and roll back an accepted
  pointer, but it will not download or activate a remote catalog until
  signing keys are configured. A downloaded definition is never applied
  automatically.
- **Git file rows now open the same properties menu as Files**, including open,
  copy, rename, and download actions.
- **Command Code permission screens now show as Hub approval cards.** You can
  allow or deny folder trust, file edits, and tool runs from the dashboard
  instead of using the terminal's arrow keys. Commands that do not ask, such as
  git status, still do not get a card.
- **The Chat tab now shows Command Code conversations**, including what it read,
  the commands it ran, and their results — the same view Claude Code and Codex
  sessions already had, read from Command Code's own session file instead of
  scraped from the terminal. Approval cards keep coming from the terminal, since
  Command Code's permission screens are never written to that file. The raw
  log button (📄) above the input box now finds that file for a Command Code
  session too, so you can copy its path or open its folder.
- **Sent history now shows long messages as six-line previews** with a control
  on each message to show the full text or collapse it again. Short messages
  remain fully visible, and copying always includes the complete message.
- **A strip above the terminal now lists the sessions of the project you have
  open**, so you can move between the sessions of one repository without going
  back to the sidebar. Each entry shows the session's state, its `#number`, its
  CLI and its branch; a long branch name is shortened in the middle rather than
  at the end, so two relay children on `feature/…-alpha` and `feature/…-bravo`
  stay apart, and hovering shows the whole name. Sessions outside a git
  repository simply show no branch. The strip steps aside on the approval and
  orchestration tabs, on the multi tab it carries the scope toggle below
  instead of the session list, and it does not appear on a phone.
  **Its height follows your terminal font size**, and you can drag the edge
  between the strip and the terminal to change it — double-click that edge to
  go back to the font-proportional default. The height you drag to is
  remembered in that browser only.
- **The multi tab can now show only the sessions of the project you have
  open.** Two buttons above the grid switch between *This project only* — which
  names the open project, so you can see which one it means — and *All*, which
  is the default and the behaviour you had before. If more sessions match than
  the grid has panes, the count that did not fit is shown beside the buttons.
  The choice is remembered in that browser only, and *This project only* cannot
  be picked until a project is open. Changing the scope never rewrites the pane
  order you dragged into place: sessions hidden by the scope keep their spot, so
  going back to *All* gives you the same arrangement as before.
- **Each project now remembers the session and the tab you last had open**, and
  reloading the page brings back the project you were last in. Going to another
  project and coming back puts you where you left off instead of at the first
  session. The memory is kept on the Hub, so a second browser or another
  computer opens the same project, session and tab. If the session you were on
  has ended, the project opens at its first session instead — no error, no blank
  screen — and that becomes what is remembered. Nothing is remembered until you
  open a project, and a project that no longer has any sessions is simply not
  reopened. The strip height and the multi-tab scope stay per-browser as before.
- **A session can now be started with a reasoning effort, an execution mode and
  a permission tier.** The three travel together through every launch path —
  `POST /api/spawn`, `orchestrate spawn`, `orchestrate relay` and the relay's
  own children. The New Session form gets an effort field; the spawn
  confirmation dialog shows all three, so whoever approves a child can see and
  change them (or clear them) before it starts. Effort maps to each CLI's own flag (`claude --effort`,
  `codex -c model_reasoning_effort`, `opencode --variant`); providers with no
  such flag (Copilot, Cursor Agent, Grok, Command Code, and any custom
  provider) simply do not show the field, and a request that names one of them
  with an effort is rejected rather than silently ignored. On the CLI it is
  `--effort` / `--execution-mode` / `--permission` for `orchestrate spawn`, and
  `--impl provider[/model][@effort]` (same for `--review` / `--strong`) plus
  role-wide `--execution-mode` and `--permission` for `orchestrate relay`; the
  relay dialog gained a permission tier per role, next to its CLI, model and
  subscription columns, and remembers it like every other field there. The
  effort you pick is remembered per provider in the New Session form and per
  role for children. **A permission tier is remembered only when you ask for
  it**: the spawn confirmation dialog and the derive dialog carry a "use this
  tier for this role next time" checkbox under the tier select, and that
  checkbox is the only thing that writes `user_prefs.spawn.role_permission` —
  an AI conductor's own request cannot, and unticking it forgets that role
  again. What it is remembered for is the next child of that role an AI asks
  for: the confirmation dialog opens with the remembered tier already selected,
  so what you approve is what you chose last time.
  (What `execution_mode` does is the headless entry below.) Leaving all three
  out changes nothing — every existing call starts exactly the session it did
  before.

- **A 🌱 button on every AI session card starts a new session derived from that
  one.** Two kinds: a **handoff**, a successor that continues the same work in a
  different CLI (what the ↪ handoff board already did), and a **child**, a
  worker with a role that reports back to this session (what until now only an
  AI conductor's `orchestrate spawn` could start). One dialog for both, with the
  CLI, subscription profile, model, effort, execution mode and permission tier
  in the same place, plus the permissions the new session will actually start
  with — the same disclosure the spawn confirmation dialog shows. The text that
  gets sent is always visible and editable before you press Start: a handoff
  starts from the predecessor's handoff board, a child from its role name.
  **A child you start from the screen does not raise a spawn confirmation** —
  you pressing the button is the approval — and it runs at the attended tier, so
  its approvals arrive in the Hub's approval panel like any session you started
  yourself. The depth and child-count limits still apply. The handoff board's
  own launch form (the low-quota banner and the ↪ list) now opens this same
  dialog, so there is one place a session gets started from another. Handoff
  targets are unchanged: a different CLI only, never another subscription
  profile of the same one.

- **A handoff can now carry the predecessor's conversation log and a memo it
  wrote — as paths, never as content.** Claude and Codex keep their own
  transcript on your disk; the Hub records where (per subscription profile) on
  the handoff board, and the handoff text now names that file and how to read
  it. **This works after the predecessor has stopped**, which is the case the
  board alone could never cover: a Claude session that hit its limit can be
  continued in Codex from its own conversation. Separately, the low-quota notice
  gains an "ask it to write a handoff memo" button: the still-running session is
  asked once to write `~/.many-ai-cli/handoff/s<id>.note.md` (next step,
  unverified assumptions, open questions, the md it had open), and the Hub
  records that path once the file is there — `handoff.note_on_threshold` chooses
  `ask` (default, you press the button), `auto` or `off`, because writing it
  spends the predecessor's own tokens. Both paths appear in the derive dialog
  before you press Start, and the memo is swept by the same 14-day retention as
  the board. Nothing from inside either file passes through the Hub: the
  successor opens them with its own tools.

- **Sessions linked by a handoff now show it.** The successor's card carries a
  `↪ #N` chip pointing back at its predecessor, a live predecessor's card
  carries a `Successor #M` chip, and the ↪ list marks the rows that were handed
  off. Clicking a chip switches to that session, or opens the ↪ list when that
  session has already ended. This is a display link only — a successor is an
  equal new parent, not a child, and nothing about grouping or the
  orchestration tree changes.

- **A session can now run in the CLI's own non-interactive mode instead of on a
  terminal.** `execution_mode` takes `interactive` (a PTY and a TUI, what every
  session is today), `headless` (the provider's own print mode — `claude -p`,
  `grok -p`, `cursor-agent -p`, `opencode run`, `copilot -p`, `command-code -p`
  — with no PTY, the instruction handed over at startup, and the process's exit
  deciding the outcome: exit 0 completed, anything else failed), or `auto`,
  which picks headless when nobody is watching the session and the CLI can do
  it, and interactive otherwise. Asking for `headless` where the CLI has no
  such mode is refused outright — never quietly downgraded to an interactive
  session that then sits waiting for someone to type. Codex is deliberately
  not headless-capable yet: `codex exec` rejects the approval flag every
  unattended Codex child is started with, so a headless Codex launch would only
  fail to parse. A headless session appears in the list like any other, with a
  `Headless` chip, its output streaming into the terminal pane; the input box is
  disabled there, because the CLI closed its input when it started. Stop one by
  closing its card, which ends the whole process tree. **Any CLI with a print
  mode can be added without a new build** — give its `custom_providers:` entry a
  `headless:` block with the flags that select that mode and `format: text`, and
  it becomes usable as an unattended worker. **The relay can run this way too**,
  and there each instruction is one process: the Hub starts a worker with the
  instruction as its prompt, the process exit says that instruction is finished,
  and the next one starts a new worker (a `## DONE` line is no longer required,
  though the reviewer's `verdict:` line still is). A Hub restart cannot
  reattach to such a worker, so a headless relay stops with `hub_restart` and
  can be resumed, which starts a fresh worker and continues from the git
  history. **The default is unchanged: everything stays interactive.** Set
  `orchestration.child_execution_mode` for `orchestrate spawn`'s children and
  `orchestration.relay_execution_mode` for relay roles (each `auto` /
  `interactive` / `headless`), or pass `--execution-mode` per launch.
- **Desktop notification and sound can now also fire when a session finishes a
  run and goes back to idle, not only when it needs approval.** A short run
  (under 20 seconds) does not ring one. A new **"Notify when a run finishes"**
  toggle in Settings → Notify/Sound (on by default) sits on top of the
  existing desktop-notification and sound switches, and a bell button on each
  session card mutes this per session — that mute lives in the browser only
  and is forgotten on a Hub restart.
- **Review now has its own tab in the top bar**, next to Git, instead of only
  being reachable from Files' + menu or a chat turn's "Review" link. Like
  Files and Git it loads lazily on first click. Opening it from any of the
  three entry points shows the same Review pane and highlights the same tab.
  A session whose folder is not a git repository shows a plain explanation
  instead of a diff.
- **`Ctrl+K` is now a command palette, not just cross-session search.** Above
  the search results it now lists commands — jump to the next pending
  approval or the next idle session, start a new session, open Review, Files,
  or Git for the current session, jump to Settings → Notify or Approval, or
  show the keyboard shortcut list — and `↑`/`↓` + `Enter` move through both
  the commands and the search results below them. Typing filters both by
  label and by keyword (English and Japanese). A command that does not apply
  right now, such as no pending approvals, stays visible but greyed out with
  a reason instead of disappearing. **`?` opens a list of every keyboard
  shortcut**, including `Ctrl+K` and `Alt+1..9`; it does nothing while typing
  in a text field or while another overlay is open.
- **The Workflow popup can now show a live tree of subagents**, not just
  Workflow's own phases and agents. A chip appears above the input box even
  without a Workflow running — for example "Subagents (1 running · 2 done ·
  13m)" — and opening it lists each child indented under the instruction that
  spawned it, with its current tool and target, how long it has been running,
  and how many seconds since it last did anything. Finished children stay in
  the list, dimmed, instead of disappearing, until the next turn starts a
  fresh batch. So far this reads Claude Code's `Agent` tool.
- **The Workflow popup's subagent tree (above) now also reads Codex's spawned
  agents** (`spawn_agent`), not just Claude Code's. A Codex child shows the
  same nickname, current tool, and running/done/failed state as a Claude
  child, in the same tree.
- **The Workflow popup's subagent tree (above) now also reads Grok Build's
  spawned agents** (`subagents`), not just Claude Code's and Codex's. A Grok
  child shows the same current tool and running/done/failed state as a
  Claude or Codex child, in the same tree.
- **You can add your own colour themes.** Settings → General → Theme has an
  **Add** button next to Light and Dark: give the theme a name (up to 16
  characters), pick Light or Dark as its base, and set its *Tint* and
  *Contrast*. The terminal's colours follow the theme too. Up to 20 themes can
  be kept; while one of them is selected, the same place lets you adjust it
  or **Delete** it. They are saved with your
  other display settings on the Hub (`display.custom_themes`), which checks
  each theme's name and ranges before storing it.
- **The handoff list can now be searched, and running sessions sort above
  finished ones.** Type a number, the CLI name shown on screen, or part of
  the folder path to filter, case-insensitively; within each group, entries
  stay ordered by session number, newest first. The text shown when nothing
  matches your search is different from the text shown when there are no
  handoffs recorded at all.

### Changed
- CLI update rows now use the same rotating ring as running sessions while an
  update is queued or running, in both the initial screen and AI CLI settings.
- **After updating, reload any dashboard tab that was open before the update.**
  The Hub now tells the page about approvals in a new form that the previous
  version's page does not read, so a tab left open across the update does not
  show the approval panel for approvals the Hub opens. Reloading the tab loads
  the new page.
- **Claude Code and Codex sessions now get their first instruction as a launch
  argument instead of having it typed into their screen.** This covers
  orchestration children, a conductor started with the Orchestration button
  (its role guide), and a session started with a first instruction (for example
  a handoff). The CLI keeps the instruction through its own startup questions
  (folder trust, update notices) and starts on it once they are answered, so
  nothing the Hub types can land on the wrong screen. Your input is no longer
  held while such a session starts, so you can answer those questions right
  away. For a child, the Hub counts the instruction as received when it first
  appears in the CLI's own transcript. Until the child has taken it — while
  the CLI is still starting or sits on a startup screen — the Hub types
  nothing into it: `orchestrate send` returns an error (`409
  child_not_ready`) instead, and the relay's reminder is not typed either. A
  child waiting on a startup screen before its input box, folder trust or any
  other, is reported once to the conductor and the board, and is not counted
  as timed out, so `orchestration.timeout_respawn` does not start a second
  child on the same work. A conductor started with an instruction still
  receives only its role guide, as before.
  On Windows, when the CLI is started through `cmd.exe` (which cuts an argument
  at its first newline) or the instruction is very long, the argument is a
  one-line pointer to a private file under `~/.many-ai-cli/tmp` that is removed
  when the session ends. Other CLIs keep the typed route. As with headless
  children, the instruction can be read from the machine's process list while
  the session runs.
- **The approval patterns you add in `~/.many-ai-cli/approval-patterns/` now
  drive the Hub's detection of CLI approval prompts.** They used to apply only
  in an open browser tab. The Hub rereads them at startup and whenever the
  settings screen or an official update rewrites the files.
- **✕ on the approval panel now folds it into a one-line strip instead of
  hiding it.** The strip sits just above the input bar and shows that an
  approval is waiting along with the start of the question; click it (or focus
  it and press Enter) to open the panel again. While the panel is folded, your
  keys go to the terminal, so you can read what the panel was covering or
  answer the CLI directly. The one exception is an empty send (Enter or the
  send button with nothing typed) while a high-risk approval is folded: it is
  held back, and a toast asks you to open the strip and answer in the panel.
  The approval stays pending, and the same approval
  stays folded when you reload the page (each browser tab keeps its own). The
  ✕ on the multi-question notice, the "✕ Approval" button at the bottom right
  of the terminal, and closing the mobile approval sheet all fold the same way.
- **Voice input now runs on the shared `vtype-core` engine.** The speech
  recognition and Whisper recording code moved out of many-ai-cli into
  `vtype-core`, the library behind the vtype browser extension, and is bundled
  with the Hub as before. The voice button, the voice bar, Alt+V, Esc, the
  voice diagnostics and the Whisper settings are meant to look and work as
  before. The wake word stays disabled, as it already was.
- **Clicking a project header in the sidebar now opens that project instead of
  folding it away.** The click puts you in the project's first session, and the
  open project is marked with a tinted header row and a line down its left edge;
  folding and unfolding moved to the ▼ arrow beside the name, which you can now
  also reach with Tab and press with Enter or Space. A project with no sessions
  is not something you can open: its name is dimmed and the pointer stays an
  arrow. The ⊞ ☆ ✕ buttons and dragging a project to reorder it work exactly as
  before.

- **Child sessions no longer have only one permission setting to choose from.**
  Until now a child spawned by an AI conductor or by the relay was simply given
  full access — `--permission-mode bypassPermissions`, or for Codex
  `--sandbox danger-full-access` — because a child that stops at an approval
  prompt nobody is watching is a child that never finishes. There are now three
  tiers. **Attended** adds nothing at all, so the child's approvals arrive in
  the Hub's approval panel and you answer them, the same as a session you
  started yourself. **Bounded** asks nothing but allows only what is on a list:
  Claude runs with `--permission-mode dontAsk` plus an `--allowedTools`
  allowlist, Codex with `--ask-for-approval never --sandbox workspace-write`,
  Copilot with an `--allow-tool` list (Copilot has no auto-deny, so a tool
  outside the list still prompts and that prompt reaches the approval panel),
  and OpenCode with `--auto` plus deny rules in `opencode.json`. **Full access** is what children get today. The
  built-in bounded allowlist lets a child read, edit, run `go test` / `go vet` /
  `gofmt` / `bun run check`, and record its work with `git add` / `git commit`;
  `git push`, `git reset`, `git clean` and `rm` are deliberately left out, so a
  child that reaches for one is blocked and says so instead of doing it. Adjust
  it with `orchestration.bounded_allowed_tools` (per provider) in
  `config.yaml`. The spawn confirmation dialog now has the tier as a field, and
  the permissions it shows change as you switch tier or CLI, so what you read
  before approving is what the child starts with. Grok and Cursor Agent have no
  way to run unattended without granting everything, so choosing bounded for
  them starts a full-access child and the dialog says so rather than letting a
  narrowed request quietly become full access. **The default is unchanged**: an
  unattended child still gets full access. Set
  `orchestration.child_permission_default: bounded` to move unattended children
  (the conductor's and the relay's) to the bounded tier.

- The running-session indicator in the session list now spins instead of pulsing.
  The old dot only grew from about 6px to 9px on a 1.4-second cycle, which was too
  small a change to notice at a glance on a dark card. It now reuses the
  dashed-ring icon already used for "processing" and rotates it, a much more
  visible way to say "something is happening" that doesn't depend on spotting
  a color change. Standby sessions are unaffected. The icon also moved to
  sit before the `#N` session number instead of after it, so it lands at the
  same horizontal position on every card regardless of how many digits the
  number has — easier to scan down a long list for what's still running.

- **The live status line above the terminal and the Workflow chip and popup
  now use the same state icons as the session cards and the session strip.**
  They used to draw their own round spinner and text marks (✓ ✗ ○), so one
  session in one state could look like two different things on the same
  screen. Running is the dashed ring, waiting for approval the flag, waiting
  for input the keyboard, idle the circle, and a finished or failed Workflow
  agent a check or a cross. The live status line now also shows when a
  session is waiting for approval or input, not only whether it is running.
  The icon keeps turning even when the OS asks to reduce motion, because the
  turning is what tells running from idle.

- **The provider order you drag into place in New Session is now shared with
  the first-run screen's install status list and with AI Usage Links.** You
  can drag the installed rows in the install status list too, and the other
  screens follow; reordering there leaves Shell and *Add AI CLI* where they
  were in New Session. The order is still stored in this browser only, and
  Settings → *New session provider order* → *Reset to default* puts all three
  back. Touch devices cannot reorder providers, and the install status rows
  cannot be dragged while an update is running.

- **Model suggestions for Cursor Agent and Grok now come from the installed
  CLI first.** The Hub asks `cursor-agent --list-models` or `grok models`,
  keeps the answer for 10 minutes (3 minutes after a failure), and falls back
  to the shared list in `resources/models/defaults.json` when the CLI cannot
  answer. That shared list, which Claude Code's, Codex's and Copilot's
  suggestions come from, was also brought up to date.

- **When the dashboard fails partway through starting up, it now says so
  instead of staying on "Loading..." forever.** A bar across the top says the
  page failed to load and has a **Reload** button; the error itself goes to
  the browser console, not the page. Until now nothing on the page said what
  had happened.

- **The ✕ close buttons across panels and dialogs now look and behave the same.**
  Eleven of them had drifted apart into their own stylesheets — sizes from
  0.85rem to 1.5rem, four different hover treatments, and one (the bug report
  dialog) with no hover at all. They now share one rule: the same size for a
  dropdown or panel header, one step larger for a standalone dialog, and a red
  hover on every one of them, since closing is not undoable. Along the way the
  relay dialog's ✕ turned out to be missing from the "close button on the left"
  setting entirely — it ignored that preference and stayed on the right. It is
  registered now, so all eleven follow it.

- The handoff preview is now an editable textarea instead of a read-only block,
  so the text that becomes the successor session's `initial_prompt` can be
  corrected before you start it. Pressing Start is still the approval by itself
  — no extra confirmation step was added.

- **A subscription profile's `settings.json` is now kept in step with your
  default settings at launch instead of being copied once.** Hooks,
  permissions and the feature switches are the ones you maintain in your own
  `~/.claude/settings.json`, so a switch you add there now reaches the profiles
  you created months ago; until now the copy was taken when the profile was
  first prepared and never looked at again, and nothing on screen said the two
  had drifted apart. What the CLI writes for itself stays with the profile —
  the theme, the effort level, the chosen model and the auto mode body are read
  from the profile and left alone — and a key only the profile has is kept.
  Nothing is written when the two already agree.

- **`many-ai-cli doctor` now says when a subscription profile's settings
  disagree with your default ones**, naming the settings involved: the ones your
  default configuration has and the profile does not, and the ones both have
  with different values. Only the names — never a value or a file path — so the
  report stays safe to paste anywhere. What the CLI writes for itself, such as
  the theme or the chosen model, is not reported, and the row clears itself the
  next time you start a session with that profile, which is when the two are
  brought back into step.

- **A subscription profile can now opt out of that sync, or change which
  settings it owns.** Three keys in `config.yaml` decide it per profile:
  `settings_sync: false` puts one profile back on the old rule — carried in once
  if it has nothing, never touched again — while `profile_owned_keys` adds
  settings the profile keeps for itself (`enabledPlugins`, when the plugin set is
  meant to differ per profile) and `default_wins_keys` hands one back to your
  default file (`theme`, when every profile should look the same). They are
  hand-written only: the Hub UI never sets them, and renaming a profile or
  turning it off from Settings leaves them as you wrote them. A profile that
  writes none of them behaves exactly as before, and `many-ai-cli doctor` says
  in one line which settings a profile that uses them has taken over — names
  only, never values.

- **Codex's and Grok's `config.toml` are now kept in step with your default
  ones too**, under the same rules as Claude's `settings.json`: the approval
  policy, the sandbox mode, the MCP servers and the feature flags come from
  your own file at every launch, while what each CLI writes for itself stays
  with the profile — `projects`, `tui`, `notice`, `windows`, `model`,
  `model_reasoning_effort` and `hooks` for Codex, `cli` and `ui` for Grok.
  Grok's `trusted_folders.toml` is still carried in once and never touched
  again. One thing to know before you upgrade: a profile's `config.toml` is
  parsed and written back rather than patched, so the first pass that changes
  something drops that copy's comments and sorts its keys. Your own
  `~/.codex/config.toml` and `~/.grok/config.toml` are only ever read. This
  adds one dependency, `github.com/pelletier/go-toml/v2` (MIT), recorded in
  `THIRD_PARTY_NOTICES.md`.
- **The bundled slash-command references catch up with the latest Claude
  Code, GitHub Copilot CLI and Command Code.** Claude Code gains
  `/artifacts`, `/auto-mode-setup`, `/design`, `/output-style`,
  `/skill-doctor`, `/theme` and `/version`; GitHub Copilot CLI gains
  `/collect-debug-logs`, `/computer`, `/move`, `/vim` and `/worktree`; and
  Command Code gains `/loop`. Nine more names found in Command Code were left
  out because no registration for them could be found; typing them by hand
  works as before (`resources/slash-commands/`).

### Removed

- **The "↻ Approval" button at the bottom right of the terminal.** It redrew an
  approval the browser had failed to show; the dashboard now always draws the
  Hub's record, so there is nothing left to redraw. To reopen an approval you
  folded with ✕, click its strip. The "✕ Approval" button there now shows only
  while the approval panel is open, and "↻ Re-detect" on the notice about an
  unreadable approval block now asks the Hub to read the terminal screen again.

### Fixed

- **Session cards keep two rows when a completion summary appears or clears.**
  The summary uses the remaining space in the second row, with ellipsis and a
  full-text tooltip, while the context gauge, child toggle and branch remain
  outside the shrinking text area.
- **Terminal path detection no longer stalls on long runs of closing punctuation
  inside a filename.** Suffix trimming now scans once instead of using a nested
  regular expression with exponential backtracking.
- **Codex 0.157.0 and later start again in a subscription profile on Windows.**
  That release creates a socket under the profile folder, and Windows refuses
  socket paths longer than 108 bytes, so a profile whose id came from a long
  display name failed with `path must be shorter than SUN_LEN`. Profile folders
  now have their own short name (`p1`, `p2`, …, stored as `dir` in
  `config.yaml`), kept apart from the id and display name. Profiles added
  earlier keep their id as the folder name; to move one, stop the Hub, rename
  the folder, add a matching `dir:` line, and recreate the junction
  `packages/app-server-daemon/current` inside it (Codex leaves it pointing at
  the old path, and the next launch fails with `daemon executable not found`).
  Two profiles pointing at the same folder are now reported as a configuration
  warning.
- **Codex questions and approval panels no longer go missing after you start a
  new conversation inside the same Codex session (for example with `/new`).**
  Codex writes the new conversation to a new rollout file, but the Hub found the
  file only by the session's start time and kept reading the first one. That old
  file was still readable, so the Hub never fell back to reading the terminal
  screen, and the question was lost without a trace. The Hub now notices the
  newer conversation in the same folder and switches to it, without relying on
  Codex hooks. It ignores Codex's own subagent conversations. If another Codex
  session is running in the same folder with the same account, the Hub cannot
  tell whose conversation it is, so it reads approvals from the terminal screen
  instead and logs a warning.
- **A child session started in a folder the CLI had not trusted yet is no longer
  quit (Claude Code) or trusted on your behalf (Codex) by the Hub.** When the
  CLI opened with its "do you trust this folder?" question, the Hub could not
  read it, waited 45 seconds for the input box, and then typed the child's first
  instruction and Enter into the question. Claude Code 2.1.281 lists "No, exit"
  first, so that Enter quit the child; Codex v0.156.1 lists "Trust and continue"
  first, so it trusted the folder without asking you. The Hub now recognises
  these questions (and Claude's external CLAUDE.md import question), types
  nothing into them, and tells the conductor and the board that the child is
  waiting for you to answer in the child session. This guards the CLIs that
  still have their first instruction typed in; Claude Code and Codex now get it
  as a launch argument (see Changed), and the approval dialog can register the
  folder as trusted up front (see Added). The hidden usage probe also picks the
  trust option by its text instead of pressing Enter.
- **The toast shown while the Hub holds your input for a session that is
  still receiving its first instruction no longer says "wrapper not
  connected".** The wrapper was connected; the Hub was holding your keys until
  the first instruction had been sent. The toast now says so, and the "wrapper
  not connected" wording is kept for the case it describes.
- **The approval panel now shows up as soon as you switch to a session, reload
  the page, or reconnect.** An approval that arrived while you were looking at
  another session could stay invisible after you switched to it — the panel was
  blank or missing, and ↻ Approval did not bring it back. The browser used to
  rebuild approvals from terminal text and retry on timers. The Hub now keeps
  each session's pending approval as a single record, sends the current records
  to a browser when it connects and every change after that, and the dashboard
  only draws those records.
- **"Pending" and approval notifications (Web Push, ntfy / webhook) no longer
  need an open dashboard.** Approval-marker questions, Claude's AskUserQuestion
  picker, `(Y:1/N:0)` questions without a marker, `Q1:`-style sequential
  questions, and the older numbered "which option" questions used to be picked
  up only by an open browser tab reading the terminal, so with no tab open the
  session never showed Pending and nothing was sent. The Hub now detects all of
  them itself. The questions without a marker are shown once the AI has stopped
  writing, so a numbered list in the middle of its work is no longer taken for
  a question. With Claude Code and Codex, such a question is also withdrawn if
  the AI carries on without waiting for your answer.
- **A CLI's own approval prompt notifies once instead of possibly twice.**
- **A question you have already answered no longer comes back as Pending in
  Grok, Copilot, Cursor Agent, OpenCode and Command Code sessions.** These
  sessions read questions from the terminal, and an answered question stays on
  screen. When the CLI showed its own approval prompt afterwards, or the Hub
  was restarted, the Hub could forget that the question on screen had been
  answered and show it again with a new notification. It now keeps the answer
  across the CLI's approval prompt and, after a restart, looks it up in the
  session's approval history. A question you had not answered still comes back
  after a restart.
- **⊟ (compact text) on the approval panel now also works for batch approvals
  and multi-question prompts.** It used to shorten only the panel's label and
  buttons, so a batch approval kept its full height and a single question kept
  its full text. Now the preamble, the question tabs, the question text, the
  selected answer's details and the command summary each shrink to one line
  too; ⊞ shows the full text again.
- **Git errors now say why the command failed.** When a pre-commit hook refuses
  a commit, the dialog used to show only `git command failed`, because any
  output containing a path was dropped wholesale — and hook output almost
  always contains paths, so the reason was lost every single time. The Hub now
  redacts just the absolute paths and remote URLs and keeps the rest, so you
  can read what the hook said and what to do about it. Repository-relative
  paths stay visible. Long output is cut to twelve lines with a pointer to the
  Hub log. This applies to every Git action, not only Commit all.
- **A session running subagents is no longer reported as stalled.** Claude Code
  writes a subagent's output to its own file rather than to the session
  transcript, so a session that spent half an hour on a subagent was working
  normally while the dashboard showed the "not progressing" warning — measured
  at 33 minutes of silence in the session transcript for one subagent run. The
  Hub now counts activity in the session's `subagents` directory as progress.
  The warning is unchanged for sessions that really are stuck.
- **Selecting a session card in another project now updates the open project and
  its session strip while keeping the session you selected active.**
- **Low-quota handoff notices now identify the limiting usage window and its
  remaining percentage**, such as `Weekly limit: 7% remaining`, instead of
  leaving you to guess whether the 5-hour or weekly allowance triggered it.
- **A subscription's usage past its limit no longer reads as 0% used, and its
  handoff banner no longer stays silent.** The Hub rounded a 5h/7d usage
  percentage above 100 down to 0, which a fully-used session then displayed as
  untouched; the value is now clamped to 100. The handoff banner used to fire
  once per session, so a 5-hour banner could suppress the 7-day banner when
  its own threshold was crossed later; the "already notified" record is now
  kept per session-and-window instead. This has been checked with synthetic
  input only; the real `statusLine` value a CLI reports once past its limit
  has not been observed.
- Terminal scrollbar drags now remain manual scrolls when the pointer is held
  before moving, preventing bottom-follow from pinning the thumb to the bottom
  while the displayed text moves elsewhere.
- **Right-clicking a backtick-wrapped Windows path now offers Open in
  modal again** (and Open in MANY-AI-CLI, which uses the same check).
  Footer paths such as `` `D:\src\…\file.ts` `` were detected with the
  closing backtick still attached, so the dashboard treated a previewable
  `.ts` / `.md` file as an unknown type and hid those two items. Quotes
  were already stripped; backticks now stop the Windows path match the
  same way Unix and relative paths already did (`web/src/app/path-detect.ts`).
- **A file path that a CLI wraps onto the next line is once again one
  clickable link.** Grok (and other TUIs) insert a real newline when a long
  Windows path hits the terminal width, so the dashboard used to treat
  `…2026-` and `09-12.md` as two different files. Clicking either fragment
  could not open the preview or the default app. Soft wraps that xterm itself
  makes were already joined; the same join now covers the CLI's own line
  breaks when the next line is clearly the rest of the path
  (`web/src/app/path-detect.ts`, `terminal.ts`).
- **You can leave Grok conversation history without pressing Close.** Opening
  Terminal, Git, History, or another tab now dismisses the read-only overlay,
  including a second click on the already-active Terminal tab. Close and
  Escape still work. The older PTY history overlay follows the same rule
  (`web/src/app/settings.ts`, `terminal.ts`, `grok-chat-viewer.ts`,
  `history-viewer.ts`).
- **The session strip's running-state icon now uses the same green as the
  sidebar card**, so an active session is not a muted default colour on the
  strip and a green badge in the list.
- **The derive dialog (and the spawn confirmation dialog) now lists models
  for the CLI you picked, not the CLI last selected in New Session.**
  The model field had been sharing New Session's datalist, so handing off a
  Codex session to Claude Code while the New Session form was on Grok showed
  Grok models. Each dialog now has its own list, rebuilt when you change CLI,
  and a model that belongs to another CLI is cleared instead of being sent.
- **Reloading the dashboard could leave a Claude Code or opencode terminal
  pane unable to scroll up, with no scrollbar and no pseudo scroll rail.**
  The Hub replayed only the raw PTY bytes still inside its per-session ring
  buffer; the `ESC[?1049h` that put the CLI into the alternate screen buffer
  is sent once near session start and had long since fallen out of that
  window, so a freshly reconnected browser rendered the replay as the normal
  screen buffer while the CLI itself stayed on the alternate one. The Hub now
  tracks each session's alternate-screen state as it parses PTY output and
  prepends `ESC[?1049h` to the replay whenever a session is currently on the
  alternate screen, after the replay window is cut so it does not get counted
  against the window itself (`internal/hub/vt_buffer.go`,
  `internal/hub/server.go`, `internal/hub/ui_broadcast.go`).
- **Opening the provider selector now hides the Remember help tooltip while the
  list is open**, so it cannot cover the available options.
- **Sent history stays tied to the session that opened it.** A delayed history
  restore can no longer replace another session's open list, and the modal
  title identifies its session.
- **The Workflow chip no longer appears for a Claude Code session that never
  ran a Workflow.** Claude Code's own "Dynamic workflows" tip text contains
  the word "workflow", and the persistent agent-status lines under the input
  box (for example a running subagent) matched the same agent-row pattern the
  Workflow parser uses, together producing a chip with a garbled name and a
  bogus completion count. The tip line and the lines below the input box's
  own boundary are no longer read as Workflow output
  (`web/src/app/workflow-progress.ts`, `internal/hub/workflow_scan.go`).
- **Opening a section in Settings no longer switches the view back to the
  basic level.** With the switch at the top of Settings on *All*, clicking a
  section heading such as Token/Cost Statusbar — or any control inside a
  section that the basic level also shows — switched the view to basic and
  saved that, so every all-only section disappeared until you switched back.
  This had been the case since the *Basic* / *All* switch arrived in 0.5.0.
- **A session that has been running in the background no longer opens as a
  nearly blank screen with scattered fragments.** The dashboard kept only the
  last 100 KB of a background session's output and dropped the rest. A CLI
  that redraws only the parts of the screen that changed — Grok Build, which
  fills 100 KB in about 25 seconds — was then left with most of its screen
  never drawn, and switching away and back did not repair it. Background
  output is no longer dropped: once that much has piled up, it is written to
  the hidden terminal straight away (`web/src/app/terminal.ts`).
- **↑ up / ↓ down now go all the way to the start or the end of a Claude Code
  (or other alternate-screen) session's history.** Each press used to send 12
  scroll steps, which often stopped short. They now keep scrolling until the
  screen stops moving — in the main pane, the multi tab and the pop-out grid —
  and a mouse wheel or drag takes over at once.
- **Command Code is now offered as a handoff successor.** It was missing from
  the list of CLIs a session could be handed off to, although it is one of
  the built-in providers.
- **A card's child-session toggle (▶ N) is no longer pushed out of sight by
  the completion summary.** The summary shared the card's second row and
  pushed the toggle, the context gauge, the role and the branch off the right
  edge, so a folded parent had no way to show its children. The summary now
  has a row of its own, and longer text in the second row is shortened with
  an ellipsis instead.
- **The Usage menu no longer keeps showing an older Codex remaining
  percentage after a newer one is available.** The value the Hub received
  from a running session always won over a newer reading from Codex's own
  session file. The most recent observation now wins, and a Codex reply
  without rate-limit data no longer clears the last known value.
- **Cross-session search (`Ctrl+K`) now follows the dashboard language.** Its
  filters, paging buttons, status lines and messages were written in Japanese
  only.
- **The *Basic* / *All* switch at the top of Settings and the 📄 Raw log
  button now follow the dashboard language.** The switch
  showed its labels in Japanese on the English and Vietnamese screens since
  it arrived in 0.5.0. The Raw log button, its tooltip and the popup it opens
  had no translations in any language, so since 0.5.1 they showed internal
  key names such as `agent_log_button` instead of text.
- **The handoff list dialog now closes with the same ✕ button every other
  dialog in the app uses**, in its header, with the same hover and
  keyboard-focus behavior; Escape and clicking outside the dialog still work
  too. It previously ended in a bottom "Cancel" button that no other dialog
  has.
- **Codex's Sent history no longer shows the AGENTS/environment context that
  gets silently prepended to your first message.** Recent Codex rollouts
  label the origin of each content block; the Hub now keeps only the
  user-authored blocks in that view. Older rollouts, which carry no such
  labeling, are read as before.
- **An orchestration child closed from the dashboard before it finished is no
  longer reported to its parent as complete.** Dismissing a child's session
  removed it from the Hub's live session list, so the usual idle-progress
  check could no longer see it, and once its timeout passed the child was
  told to the conductor and the board as "completed without a DONE marker."
  A dismissed child now gets its own message instead — closed by the user,
  its work possibly unfinished.
- **Clicking an approval's rationale/context text to expand it now actually
  shows the full text.** In the compact display it kept the one-line ellipsis
  even while expanded; in a full-height right column the expanded text could
  grow past the panel's own edge and get clipped. The expanded block no
  longer shrinks, and now wraps onto multiple lines in compact mode too.

### Security
- The derive dialog's permission preview now follows execution mode. Choosing
  headless with the tier left at "unset" used to show the attended row (Hub
  adds nothing) while the Hub started the child at the unattended default
  (`orchestration.child_permission_default`, unset = full). The dialog now
  looks up that default from `/api/info`. Leaving the tier empty still omits
  `permission_preset` from the request, so D-12's default is unchanged.
- Git Review no longer follows untracked symlinks when synthesizing a diff. An
  untracked symlink in the work tree that pointed outside the repository
  (including secret-like files) could have its target contents sent to the
  browser. The Hub now `Lstat`s first and returns a placeholder without opening
  the target.
- Spawn-child no longer treats client JSON `origin:"ui"` as enough to skip the
  confirmation dialog (F-AI-03). The Hub keeps UI origin only when the request
  carries a Hub-minted `MANY_AI_CLI_ui_origin` capability cookie (issued on the
  HTML document path; signed with a secret that is not injected into wrapper
  environments) plus same-origin Fetch Metadata (`Sec-Fetch-Site: same-origin`
  and an allowed `Origin`). Spoofed `origin:"ui"` from curl/CLI/AI that forges
  Fetch Metadata without that cookie is treated as a conductor start and still
  requires confirmation.
- Derive-dialog `/api/info` now uses cookie-primary `apiFetch` instead of
  `/api/info?token=` (F-WEB-06), matching the handoff F-WEB-05 hygiene.
- Remaining `/api/info?token=` fetches in spawn-panel, settings, files-view,
  approval, and mobile-connect now use cookie-primary `apiFetch` as well.
- Provider Registry UI (`provider-store.ts`) and the relay dialog now use
  cookie-primary `apiFetch` instead of `?token=` (F-WEB-07). Remaining
  Hub UI query-token surfaces in `app.ts` (kill-all/shutdown/settings/
  approval/etc.), memo image `<img>` URLs, whisper `/api/voice/transcribe`
  (via `apiFetch`), detached-grid navigation, and files-asset/download
  preview URLs now rely on Cookie / Bearer instead of `?token=` in the URL
  bar or HTML attributes. Intentional Hub launch / mobile-connect share
  URLs may still carry `?token=` (D-11).
- Starting a relay through the HTTP API now requires
  `acknowledge_child_full_bypass:true` when unattended children would still get
  the built-in full permission tier (F-AI-01). The relay dialog Start button and
  `orchestrate relay` send that acknowledgment; `orchestration.child_full_bypass`
  remains default **true** (D-12). Board start also records a short full-bypass
  disclosure.
- `notifyBoardSession` now strips control bytes from board notices before they
  reach a conductor PTY. It was the one board notify path that skipped
  `sanitizeInjectText` while `notifyBoardEvent` applied it, and the two queues
  could drift. Both now go through `sanitizeBoardConductorInject`, which also
  caps a notice at 4 KiB as a backstop on the board path (F-AI-01). The safer
  default flip for `orchestration.child_full_bypass` remains declined (D-12:
  relay children would stall unattended).
- Handoff UI fetches (`/api/handoff`, `/api/handoff/:id`, `/api/spawn`) drop
  `?token=` and rely on the cookie-primary `apiFetch` path, matching the avatar
  URL hygiene fix (F-WEB-05). Other `?token=` fetches in the web UI remain.
- **The Claude Code bundled in the Docker image is updated to 2.1.163.** 2.1.162
  carried two advisories: a sandbox escape through git worktree path confusion
  that allowed unsandboxed code execution, and out-of-band data exfiltration via
  a pre-approved HuggingFace domain in WebFetch. This only affects people who run
  `many-ai-cli` from the Docker image, which ships the provider CLIs inside it;
  installs from the binary, npm, Homebrew, or winget use your own Claude Code and
  are unaffected. The pin is kept in step across all four places that carry it
  (`deploy/docker/provider-cli/package.json` and its lockfile,
  `deploy/docker/Dockerfile`, and `scripts/check-docker-build-inputs.mjs`).
- **An AI CLI definition can no longer carry shell syntax in its executable or
  arguments.** Besides `;`, `` ` ``, `$(` and `${`, the Windows shell
  characters `&`, `|`, `<`, `>`, `^` and `%` are now refused in the
  executable, the launch, model, effort and headless arguments, and the update
  command. An AI CLI you add or edit in Settings with one of them cannot be
  saved, and a hand-written `custom_providers:` entry in `config.yaml` whose
  `command` uses one is marked with an error in Settings → AI CLI
  integrations until the character is taken out. `SECURITY.md` now says how
  to report a vulnerability.
- **Leftover per-launch temp files are now cleaned up once at Hub startup,
  not only the next time the same slot is written to.** A killed session
  could leave behind a `.claude.json` temporary copy — the default login's,
  the Hub's own env copy, or a subscription profile's, each including its
  `oauthAccount` — or a `~/.many-ai-cli/tmp/prompt-*.md` / `launch-*.md`
  instruction file. A file still in use (fresh, or its wrapper still alive —
  a wrapper reattaching after a Hub restart is not mistaken for an orphan) is
  left alone. The scan now walks the containing folder instead of using a
  glob, so a filename containing `[` is no longer skipped; a failed sweep
  only logs a kind and a count and never blocks startup.
- A one-tap approval link now has its method, Host and Origin checked before
  its token is verified, instead of after — an audit-found ordering gap
  where a forged link's claim data could be read before the request's origin
  was. An `Origin` header with no port is now treated as port 80 when
  compared against the Hub's own port.
- Command risk classification now also catches process substitution
  (`<(...)`, zsh's `=(...)`), `find`'s write-adjacent listing flags (`-fls`,
  `-fprint`, `-fprint0`, `-fprintf`), `git ... --output`, and a Windows path
  immediately followed by a shell connector or redirect (such as
  `C:\&calc.exe` or `C:\>out`) as Mid risk rather than read-only; a backslash
  right after whitespace still escapes the next character.
- An SSH launcher profile's working directory is now validated like its
  other fields, rejecting one that starts with `-` or contains a control
  character. Claude Code's per-session temporary settings file has its file
  permissions restricted to the current user immediately after it is
  written.

## [0.8.0] - 2026-09-09

### Added
- **Added the on-disk record store for the upcoming session handoff board**
  (`internal/handoff`). Nothing writes to it yet from a running session — this
  is only the foundation: a fixed, allowlisted record type and a jsonl append
  path at `~/.many-ai-cli/handoff/s<id>.jsonl`. What can go into a record is
  decided by the Go type, not by scanning free text afterward — there is no
  field a PTY transcript, a file's contents, a diff, or an environment
  variable could be put into; the one free-text field is passed through the
  existing secret-masking before it is written.
- Handoff records are retained for 14 days by default (`handoff.retention_days`)
  and cleaned up by the Hub's existing periodic maintenance sweep regardless of
  whether the feature is enabled; `handoff.enabled: false` stops any new
  writes. `many-ai-cli doctor` now reports the handoff directory's file count
  and oldest file age.
- **The handoff board now records intent, not just what finished.** The DONE
  summary format gains two optional lines — `次: <next step>` and
  `未検証: <unverified assumption>` — that a session can add to its own
  completion marker; when present, the Hub writes them as a separate
  `kind=intent` line so a successor reads what to do next, not only what was
  done. Neither line is required and nothing changes if you never write them.
- **Turn-by-turn summaries are now a settings toggle** (`handoff.intent_mode`,
  Settings → Session → "Handoff recording"). The default (`done-only`) records
  only completion summaries and intent lines, at no extra cost. Choosing "Also
  record a summary of every turn" (`turn-summary`) asks the session itself for
  a one-line summary after every turn, using the same injected-prompt +
  marker mechanism as the Git tab's AI commit message, and writes it as
  `kind=turn_summary`; it spends the session's own tokens on every turn, so it
  stays off by default.

- **A new session can now be launched with an initial instruction from the
  screen.** The new-session panel has an "Initial instruction (optional)"
  textarea; whatever is typed there is delivered to the freshly started CLI
  the same way `orchestrate spawn`'s `--initial-prompt` already is, once the
  session's input is actually ready (the same fix that stopped the confirming
  Enter from being dropped on Claude children applies here too). Leaving it
  empty launches exactly as before. This is a general-purpose way to start a
  session with a task already in hand — pass a plan file's path, say — not
  specific to any one workflow.

- **The handoff board can now hand a stuck session off to a new one.** A
  one-screen markdown is built from a session's own board (identity, recent
  completions, recent changes, its intent lines) and, once you review it, used
  as the initial instruction for a brand-new peer session on a different
  provider — never the same provider's other subscription profile, and never
  started automatically. Two entry points: a corner notice when a session's
  remaining quota drops below a threshold (`handoff.notify_remaining_percent`,
  default 10%), and a "handoff list" button (↪) in the session sidebar that
  reads the on-disk board directly, so it still works after the Hub restarts
  or the original session has already ended. The successor's own board records
  which session it continues; nothing about the two sessions is linked in the
  UI beyond that.

- **Orchestration children now wake their conductor only for actionable
  events.** Routine progress defaults to a dashboard badge and no longer fans
  out to sibling children. Completion, startup failure, timeout/idle warnings,
  delayed spawn results, and the new `## QUESTION <role> session=<id>` marker
  use an overwrite-free bounded FIFO, wait through approvals, active work,
  modals, and Codex side threads, then deliver to the conductor's main
  composer. Queue overflow keeps the full event on the board and delivers a
  board reference instead of silently dropping it.

- **The AI usage panel now has a close button.** The panel opened from the header
  Usage button could only be dismissed by clicking outside it or pressing Escape.
  It now carries a ✕ in its header, and the header sticks to the top so the
  button stays reachable while scrolling a long panel. The button follows the
  Settings → General "close buttons" side preference like every other panel
  (`web/src/index.html`, `web/src/styles.css`, `web/src/app/settings.ts`).

- **Spawn approval settings, subscription, worktree isolation, and delegation
  are now remembered per AI, not shared across them.** The new-session form
  used to keep one shared approval-setting memory, so picking
  `bypassPermissions` for Claude could leak into Grok, and starting a Codex
  session could silently erase Claude's remembered permission mode and
  subscription. Each provider's approval settings, subscription pick, worktree
  isolation, and delegation choice are now stored and restored independently,
  and switching providers with the panel still open updates them live instead
  of leaving the previous provider's values on screen. Turning "Remember" off
  now clears all four for every provider, not just approval settings, and
  nothing new is recorded while it stays off. The model field is unaffected —
  it is still never pre-filled by design. High-risk launch confirmation still
  appears every time.

- **Orchestration relay loop.** `internal/hub/relay.go`, `relay_worktree.go`,
  `relay_store.go`, and `relay_api.go` run each plan C through implementation,
  review, and fix with explicit round limits, optional strong escalation, and
  `many-ai-cli orchestrate relay` in `internal/orchestrate/orchestrate.go`.
  The dashboard dialog and timeline live in `web/src/app/relay-dialog.ts` and
  `web/src/app/orchestration-dashboard.ts`; dedicated worktrees, `relay.json`
  restore/resume, relay notifications, and no-auto-merge constraints are part
  of the initial implementation.
- **Tabs can be reordered by dragging.** Tabs in the top tab bar move with a
  drag, so frequently used sessions can sit at the left end while rarely used
  ones stay out of the way on the right. The order is stored per browser and
  survives a reload. Reordering is also available from Settings → General,
  which can restore the default order.

- **Every part of the control layout can be placed on either side
  independently, and the approval popup can dock to the left or right edge of
  the terminal.** Previously one switch moved everything together. Settings →
  General now offers separate selectors for the session card column, the input
  bar tools, and every panel close button (✕), each keeping its pre-update
  position unless you change it. The approval / question popup gains a new
  option to stand as a vertical column on the right or left side of the
  terminal instead of hugging the bottom edge; the inner edge of the column is
  draggable to widen it, and double-clicking that edge restores the default
  width. On phone widths the card column stays as the left drawer and the
  popup always docks at the bottom, exactly as before. The ⇄ button in the
  input bar still works as a shortcut and flips all of these parts to the
  opposite side at once.

- **Extra subscriptions, where the official CLI lets you stack them.** The
  dashboard already ran Claude Code, Codex CLI, GitHub Copilot CLI, Cursor
  Agent CLI, Grok Build CLI, and opencode side by
  side. What it could not do was point two sessions of the *same* CLI at two
  different monthly plans you already pay for: each official CLI remembers one
  default login. Settings → **Subscriptions** registers several accounts per
  provider, and the spawn form gains a **Subscription** selector once a
  provider has two or more, so two sessions can run on two accounts at the
  same time. This is not an API key router: it spreads sessions across plans
  you already pay for.
- **Role-based orchestration and relay spawns can pick a subscription, not
  just a provider.** The orchestration launch panel's role table and the
  relay dialog's role table each gain a Subscription selector next to CLI and
  Model, shown only when the chosen provider has two or more registered
  profiles. Hub-side, `orchestrationRoleAssignment` now carries an optional
  `subscription` and `resolveChildSubscription` resolves it ahead of the
  parent-provider and global-default fallbacks that already existed.

  Stacking extra plans works for Claude Code (`CLAUDE_CONFIG_DIR`), Codex
  (`CODEX_HOME`), Grok (`GROK_HOME`), and opencode (`XDG_DATA_HOME`). GitHub
  Copilot CLI and Cursor Agent CLI stay on a single login and are recorded as
  **unsupported**: Copilot keeps its token in the OS credential store and
  Cursor in `~/.cursor/cli-config.json`, and neither is relocatable by an
  environment variable, so two sessions would silently share one account.
  Registering a profile for them is refused rather than half-working.

  Each profile is a directory under `~/.many-ai-cli/subscriptions/<provider>/<id>`
  that the official CLI is pointed at through its own environment variable.
  Login runs the vendor's own command (`claude auth login`, `codex login`, …)
  inside a short-lived session; **many-ai-cli never reads, writes, parses, or
  stores the credential**, and `config.yaml` holds only the id, display name,
  plan label, and enabled flag. `auto` picks an enabled profile in turn and
  records the profile that was actually chosen.

  The **Usage** menu is the breakdown of that stack, not a separate product.
  Opening it shows remaining quota per profile for Claude (5h / 7d; a
  one-turn probe on demand when nothing is running), Codex (from the local
  rollout JSONL), and Grok (from the local billing log). Copilot, Cursor, and
  OpenCode stay as links to the vendor page — there is no remaining figure to
  read. Numbers are fetched when you open the menu, not on a timer.

  Nothing changes for anyone who does not open the new Settings section:
  a spawn without a profile builds a byte-for-byte identical environment
  (`internal/subscription/`, `internal/hub/subscription*.go`,
  `internal/hub/subscription_usage.go`, `internal/config/subscription.go`,
  `web/src/app/subscriptions.ts`, `web/src/app/usage-panel.ts`).

- **Spawn can start Grok, Copilot, and Cursor Agent in auto or YOLO mode.**
  The new-session form already had Claude's permission dropdown, Codex's
  sandbox/approval pair, and OpenCode's full-allow checkbox. Grok, Copilot,
  and Cursor Agent launched in each CLI's default ask mode even though the
  wrapper already knew how to pass a bypass flag. The same approval-mode
  select now appears for those three: **auto** maps to Grok
  `--permission-mode auto`, Copilot `--autopilot`, and Cursor
  `--auto-review`; **full access** maps to Grok `bypassPermissions`
  (always-approve / `--yolo`), Copilot `--allow-all`, and Cursor `--force`.
  Plan and acceptEdits stay Claude/Grok-only, because Copilot and Cursor do
  not have those permission modes. Full access still asks for confirmation
  before launch (`web/src/app/spawn-panel.ts`, `internal/wrapper/wrapper.go`,
  `internal/hub/spawn_handler.go`).

- **A long-running session now tells you how long, and whether it is actually
  stuck.** Until now a session showed one fixed "Long-running" badge after five
  minutes and never changed again, so a genuinely heavy turn and a wedged one
  looked identical for as long as you cared to wait. The badge now carries the
  elapsed time (`⚠ Long-running 38m`) and escalates at fifteen minutes.

  Separately, the Hub watches the provider's own transcript — Codex's rollout
  JSONL, Claude Code's transcript, and so on — and switches the badge to
  **Not progressing** once that file has stopped growing for ten minutes.
  PTY output cannot tell you this on its own: Codex redraws its
  `Working (36m 09s)` counter every second, so a session that has produced
  nothing for half an hour still looks busy from the terminal stream alone.
  A transcript only grows when the turn actually advances.

  Only the file's size is read, never its content — transcripts can contain
  prompts, source fragments, and credentials (`internal/hub/transcript_stall.go`,
  `web/src/app/longproc.ts`).

- **Subscription profiles mirror a linked rule file instead of copying it.**
  When your default `CLAUDE.md` (or `AGENTS.md` for Codex/Grok) is itself a
  symlink, the profile now gets a symlink to the same resolved target so
  editing the original reaches every profile with no re-seed; it falls back
  to a copy, recorded as degraded, when the link cannot be created
  (`internal/subscription/seed.go`'s `SeedMirrorFile`).
- **Which providers can report remaining quota is now a single table**
  (`internal/subscription/usage_source.go`) instead of provider names
  hand-written into several switch statements. Adding a provider means adding
  one row there plus its own file parser, not hunting every place a provider
  id was compared. No behavior changes: the Usage panel's JSON is unaffected.
  We also checked whether Cursor Agent CLI exposes remaining quota anywhere
  locally — it does not (checked on the Free tier: no usage/quota field in its
  `about`/`status` output, and no such file under its config directory), so it
  stays undetectable, same as before.


- **Command Code can be launched from the Hub — terminal and spawn only for
  now.** Command Code (`command-code`) is the seventh CLI the wrapper knows
  about: it appears in the spawn form and the provider dropdown, the
  approval-mode select maps onto its own flags (plan → `--permission-mode plan`,
  auto / acceptEdits → `--auto-accept`, full access → `--yolo`),
  `many-ai-cli doctor` reports whether it is installed and signed in, and it
  ships its own slash-command and approval-pattern resource files. **Approval
  integration is not validated yet**: the detector still needs PTY captures of
  the real approval prompt, so treat approvals in a Command Code session as
  experimental and answer them in the terminal if the action bar does not pick
  them up. Its OS aliases `cmd` / `cmdc` are deliberately not used as the
  provider id or in `shell-init`, because `cmd` collides with the Windows
  shell.

- **Any other AI CLI can be registered by hand.** `custom_providers:` in
  `config.yaml` adds an arbitrary command to the spawn dropdown; it starts and
  attaches through the PTY exactly like a built-in provider and is included in
  approval detection, with an optional `approval_pattern_source` for that CLI's
  own trigger phrases. There is no "Add provider" button anywhere in the UI —
  editing `config.yaml` is the only way in and the only way back out — and
  nothing built-in is attached to a custom provider: no `--model`, no
  permission-mode or sandbox flags, no vendor environment presets, no Ollama
  routing, no subscription profile. Leave the key out, the default, and nothing
  changes. The terms-of-service review behind the built-in list does not extend
  to whatever you point it at; that check is yours
  (`internal/config/custom_provider.go`, `README.md`).

- **Delegating to a child session now works from an ordinary session, on five of
  the six built-in CLIs.** It used to be reachable only from an orchestration
  conductor. The guidance that tells a session it *can* delegate also moved out
  of `approval-rules.md` — that file is the format contract between the Hub and
  the CLI, and a feature blurb there costs every session's resident context
  permanently — into a per-provider delivery path chosen by what each CLI
  actually accepts, checked by running `--help` against all six
  (`internal/wrapper/approval_rules.go`).

- **Terminal color is a setting now, not a config-file edit.** Settings →
  Session offers force / inherit / off (`hub.terminal_color`, default force).
  "Stop overriding" and "no color" are different outcomes — dropping the
  override still leaves color on when the launching environment has no
  `NO_COLOR` — so the choice is three-way rather than a checkbox. `TERM` /
  `COLORTERM` are still corrected in all three modes, because that is a
  statement about the terminal's capability rather than a preference. The
  setting takes effect for sessions started after the change, since the
  environment is fixed at launch (`internal/wrapper/env_color.go`).

- **Approvals are recorded in a ledger, so a dropped broadcast is recoverable
  and history is visible.** A pending approval used to exist only in the memory
  of the browser tab that received the live message; if that tab missed it,
  neither the Hub nor disk held anything to restore from, and no screen showed
  what had been approved earlier. The `approvals` table in the session store is
  now written by the marker path as well as the VT path, and read back for
  restore and for history, carrying provider, candidate key, source epoch, and
  the raw block. Suppressed malformed blocks are not written.

- **Adding a second subscription for the same provider asks you to read the
  caveats first.** The warnings about stacking plans lived only in the README
  while the screen said nothing, even though the mobile-connect flow already
  gates a comparable risk. The gate appears once, only when a provider is about
  to get its second profile — the same boundary at which the spawn form's
  subscription selector appears. Its wording is built from what the README
  already says, and it does not claim the practice is permitted: holding several
  plans is not itself forbidden, switching after hitting a limit is a separate
  matter judged by the vendor with no refund, official paid capacity comes
  first, and many-ai-cli never switches automatically on remaining quota. The
  acknowledgement is kept in `localStorage`.

- **The workflow progress modal shows what is running and what came back.** When
  the task id resolves, phases and agents are listed with model name, elapsed
  time, token count, the most recent tool operation, and a result preview; the
  `result` and `logs` fields are deliberately not read, at the type level.
  Sessions whose task id cannot be resolved fall back to the previous VT /
  journal display.

- **Every entry in the send-history modal has a copy button.** Clicking anywhere
  on a row already copied it, but nothing on screen said so — the only hint was
  a tooltip. Each row now carries a copy button in its meta line that turns into
  a check mark for the same 600 ms as the row flash, matching the chat bubble's
  hover action. Clicking the row still copies, and rows that carry an attachment
  but no text do not get a button.
### Changed
- **The spawn cwd subfolder dropdown now sorts folders by name, with favorites
  pinned to the top.** Previously, a trailing path separator listed subdirectories
  in `os.ReadDir` byte order (uppercase before lowercase), so `PlainSheet` appeared
  above `ai-audit-prompts`. Favorites stay first and both groups use the same
  basename `localeCompare` as the favorites section. The web folder browser uses
  the same name order (`web/src/app/spawn-panel.ts`).
- **The README now spells out what `orchestration.child_full_bypass` actually grants.**
  The default (`true`) starts codex children with `--sandbox danger-full-access
  --ask-for-approval never` and the other providers in their own bypass-permissions
  equivalent; a conductor's spawn is still gated by `orchestration.spawn_confirm_mode`
  (default `on`) while relay children skip that confirmation by design. Behavior is
  unchanged — only the documentation was vague (`README.md`, `README.ja.md`).

- **Close buttons all draw the same glyph.** Some close, dismiss, and clear
  buttons used `×` (U+00D7, the multiplication sign) while others used `✕`
  (U+2715), so they did not line up when they appeared next to each other. They
  all use `✕` now. Dimension labels such as `2×2` are unaffected. The files
  preview also stopped identifying its own close button by that glyph, which
  would have broken silently on this change (`web/src/index.html`,
  `web/src/app/files-view.ts`, `path-links.ts`, `settings.ts`,
  `bug-report-modal.ts`, `mobile-approval-sheet.ts`, `spawn-panel.ts`).

- **The Usage menu now makes room for multiple subscription profiles on wide
  screens.** From 900px upward, the menu expands to 840px, splits provider
  links into two columns, and places each provider's usage windows side by
  side; narrow screens retain the compact single-column layout
  (`web/src/index.html`, `web/src/styles.css`, `web/src/app/usage-panel.ts`).

- **The remote-access SSH sample now uses `~/.ssh/id_ed25519`.** The Windows
  walkthrough spelled the key out as a full Windows user-profile path, so every
  reader had to edit the line before the block would work. OpenSSH expands `~`
  in `IdentityFile` on Windows as well (checked against
  OpenSSH_for_Windows_9.5p2), so the sample is copy-paste ready as written and
  now reads the same on every platform (`README.md`, `README.ja.md`).

- **The Windows shortcut created by `setup` is now named "MANY-AI-CLI".**
  0.7.0 wrote `Many AI Hub.lnk` on the desktop. The same tray launcher is
  now `MANY-AI-CLI.lnk` on the desktop and in the Startup folder. Re-running
  `setup` removes the old name so the two do not sit side by side.
  `uninstall` still deletes the old name if it is left behind
  (`internal/setupcmd/setup_windows.go`, `internal/uninstall/uninstall_windows.go`).

- **The Windows tray now actually stays resident, and wears the app's own icon.**
  As shipped in 0.7.0 the tray only appeared if you re-ran `setup` and then
  double-clicked the desktop shortcut again after every sign-in, which is not
  what "resident" means. `setup` now also writes the same **"MANY-AI-CLI"**
  shortcut into your Startup folder — the Startup folder rather than a registry
  `Run` key, so you can find and switch it off from Explorer or Task Manager.
  The icon in the notification area is the many-ai-cli icon loaded from the
  executable's own resource at the system small-icon size, instead of the
  generic Windows application icon. Because starting at sign-in and clicking the
  desktop icon now overlap, a named mutex keeps a single tray process alive;
  a second launch opens the Hub and exits rather than adding a duplicate icon.
  `uninstall` removes the sign-in entry (`internal/tray/`,
  `internal/setupcmd/setup_windows.go`, `internal/uninstall/`).

- **Approval-waiting session cards now take visual priority over secondary metadata.**
  The card and its flag badge share one approval-waiting condition, with a tinted
  card background, filled flag badge, and the existing reduced-motion-aware pulse.
  Normal long-running, 1M, and branch metadata no longer use filled warning chips,
  while severe and stalled long-running states keep their danger treatment
  (`web/src/app/session-list.ts`, `web/src/styles.css`).

- **`many-ai-cli doctor` now flags a stale or unlinked rule-file copy.** A
  profile whose `CLAUDE.md` / `AGENTS.md` stayed a plain copy while the
  default became a symlink, or whose copy has drifted from the current
  default, gets a WARN naming the profile and file — never the contents
  (`internal/doctor/subscriptions.go`'s `subscriptionRuleFileCheck`). The
  blocks many-ai-cli writes into that file itself — the approval-rules import
  line and the delegation block — are stripped before the comparison, so a
  profile the Hub has already written to is not reported as drifted
  (`internal/wrapper/approval_rules.go`'s `StripInjectedBlocks`).


- **The sidebar is one tree, and a child session sits under its parent's
  project.** Orchestration children could land in a different group from their
  parent, and children from unrelated repositories shared one box, because a
  project had no id and was guessed from the last folder name of the cwd — a
  relay worktree ends in `.../<id>/relay`, so every one of them landed in a box
  named "relay". The Hub now hands out a `project_id` resolved from the
  repository's common Git directory, so a worktree resolves to the same project
  as its main checkout. Placement is computed by one pure function; user actions
  change sibling order and collapse state only, never which box a session
  belongs to (`web/src/app/sidebar-tree.ts`).

- **Scrolling a full-screen TUI moves by lines, not by pages.** Alternate-screen
  scrolling sent PageUp / PageDown, which jumped 13 rows at a time on a 35-row
  terminal, so a code block spanning the top or bottom edge could not be brought
  fully into view to select it. The Hub now reads the CLI's mouse tracking out
  of the PTY stream itself — xterm cancels tracking locally to protect
  selection, so its own mode flags cannot be used for this — and sends SGR wheel
  events, falling back to X10 and then to PageUp / PageDown. The pseudo scroll
  rail moved from pages to notches to match, and alternate-screen providers now
  get the same rail Codex already had.

- **Session cards are two lines, and the model name is shown raw.** The card no
  longer interprets each provider's model naming; it shows the provider's own
  string, elided with the full value in a tooltip, next to the automatic title
  and the state icon in a fixed two-line layout.

- **The Hub menu button is green while the dashboard is exposed externally.**
  Whether `tailscale serve` was running could only be seen by opening the
  dropdown. The button's own background, border, and text color now follow that
  state.
### Fixed
- **A `[MANY-AI-CLI]` question in a Claude or Codex session no longer disappears
  from the dashboard until you press ↻.** The Hub delivers these questions from
  the CLI's own transcript, which can run more than a minute ahead of what the
  terminal has painted. The browser then judged "is this still on screen?" by
  matching option labels against the terminal text, and Ink's partial repaints
  made that check fail, so it closed an unanswered question and nothing
  re-delivered it. For transcript-sourced questions the browser now leaves
  closing to the Hub: the Hub closes the question when the transcript shows
  your next message (including answers typed straight into the terminal) and
  tells every open dashboard. Switching to a session or reconnecting also
  restores a still-pending question from the approval ledger, the same path the
  ↻ button already used. Marker approvals answered from the dashboard are now
  recorded as resolved in the approval ledger; previously the lookup used a
  browser-side signature that never matched, so every such row stayed
  `pending` (`internal/hub/approval_marker_transcript.go`,
  `internal/hub/approval_native.go`, `web/src/app/approval.ts`).
- **Claude child sessions no longer stall with their first instruction sitting
  unsent in the composer.** The Hub injected the initial prompt after a 300 ms
  output lull, which on Claude Code v2.1.263 happens *before* the CLI has even
  drawn its composer or enabled bracketed paste; the text was picked up once the
  CLI started reading stdin, but the confirming Enter was lost, and the startup
  watchdog then killed the child 60 s later with a message blaming the CLI's
  model or auth settings. The Hub now waits for Claude Code's composer footer
  (`(shift+tab to cycle)`) before injecting, treats the prompt as delivered only
  once it has left the composer, resends Enter exactly once if it has not, and
  reports "still sitting in the composer" to the conductor instead of guessing
  at auth. The startup-failure notice now states only what was observed (idle
  seconds, no progress file, screen tail).
- **The session database no longer grows without bound.** Every chunk of
  terminal output was written as its own row in the `events` table, which on the
  author's machine reached 4.7 GB and over 21 million rows even with the 7-day
  retention sweep running. Past that size SQLite exceeded its 3-second timeout in
  both directions: session events were dropped on write, and the session-history
  API answered 500. Terminal output no longer creates `events` rows. Nothing is
  lost — the readable text still goes to the `messages` table and the raw bytes
  to `logs/sessions/*.log` and `*.jsonl`, and no product code read those rows.
  Existing databases stay large until retention clears them; `/api/session-store/reset`
  erases history immediately if you want the space back now
  (`internal/sessionstore/store.go`).

- **The Gemini ban precedent in the README named Google's own product as an
  offender.** The terms-of-service warning cited "OpenClaw / OpenCode /
  Antigravity" as third-party wrappers whose users were hit with `403 ToS`.
  Antigravity is Google's agentic development platform, and it was the access
  that got disabled, not the tool that caused it — the thread titles on
  Google's forum read "Antigravity / Gemini Code Assist Disabled" and were
  read as tool names. Checked against Google's own statement in
  `google-gemini/gemini-cli` Discussion #20632 (2026-02-27): the violation is
  harvesting or piggybacking on Gemini CLI's OAuth authentication, not
  wrapping as such. Both READMEs now carry the narrower rule, the tools
  actually named, and the reinstatement path (`README.md`, `README.ja.md`).

- **Grok's native tool-permission card now becomes Hub approval buttons.**
  Grok Build draws `1 (•) Yes, and don't ask again… / 2 (○) Yes, proceed /
  3 (○) No, reject` instead of Claude's `1. Yes` numbered list, so the detector
  never built options and the dashboard only showed the terminal radio (arrow
  keys). The Go VT path and the web parser now treat that radio form as the
  same 3-choice native approval as Claude (`internal/hub/approval_detector.go`,
  `web/src/app/approval-parser.ts`, `resources/approval-patterns/grok.md`).

- **Signing into a subscription no longer leaves a leftover `dist` session
  group.** The login button started the vendor CLI (`grok login`,
  `claude auth login`, …) in Hub's process working directory. When Hub itself
  was launched from the build-output folder that holds `many-ai-cli.exe`, that
  directory is named `dist`, so the session list grew a project group of that
  name. After "Signed in", `grok login` stayed in standby and the card stayed
  forever — dead-session auto-dismiss is 24 hours, and login was never marked
  as the short-lived session the changelog already described. Login now runs
  in `~/.many-ai-cli/subscription-login` and the Hub closes the session once
  the vendor CLI finishes or prints a sign-in success line
  (`internal/hub/subscription_login.go`, `internal/subscription/login_complete.go`).

- **Waiting for child spawn approval in the browser no longer leads AI conductors into duplicate spawn loops.**
  When a child session's spawn confirmation was left waiting in the browser past
  the local CLI timeout, `many-ai-cli orchestrate spawn` exited with an error
  suggesting "then retry", leading parent agents to re-submit the request and
  encounter HTTP 409 Conflict after the child was launched. The default
  client-side wait is extended from 3 to 5 minutes (overridable via
  `MANY_AI_CLI_SPAWN_TIMEOUT`), and timeout errors now explicitly instruct the
  caller not to retry, explaining that the child will start upon approval and
  deliver its session ID via orchestration notification
  (`internal/orchestrate/orchestrate.go`, `internal/orchestrate/orchestrate_test.go`).

- **The Claude approval-rules import line now lands in the profile's own `CLAUDE.md`.**
  For a session running under a subscription profile, the line was always
  written to `~/.claude/CLAUDE.md`, which that session never reads because
  `CLAUDE_CONFIG_DIR` points at the profile. The target is now resolved from
  the session's registered config dir, then `CLAUDE_CONFIG_DIR`, then
  `~/.claude`, and the same target is used when the line is removed at session
  end or dismiss. A profile whose `CLAUDE.md` is a symlink to the default gets
  the line once, not once per path
  (`internal/hub/approval_handler.go`'s `claudeRulesPath`).

- **Approval prompts are no longer suppressed after the TUI erases its previous
  frame with ECH.** The Hub's VT mirror ignored `CSI n X` (erase characters), so
  when Claude Code or Grok redrew a shorter approval block and cleared the
  leftover rows with ECH, a fragment of the old closing marker stayed in the
  mirror only. The extractor then took that stale marker as the end of the
  block, the structure check rejected it as `marker_leak`, and the user saw a
  suppression banner instead of the approval bar. Replaying the four dumps
  recorded between 2026-09-01 and 2026-09-07 reproduced all three `marker_leak`
  cases deterministically, and all three pass with ECH implemented
  (`internal/hub/vt_buffer.go`'s `eraseChars`).

- **The working-directory box now filters its folder list as you type.** Typing
  a path separator listed that directory's subfolders, but the list vanished
  the moment you typed the first letter of the folder you were heading for.
  Characters after the last separator are now a filter over that same list:
  `…\public\o` keeps the subfolder section and leaves the folders whose name
  contains `o`, ordered prefix matches first, then favorites, then name, with
  the matched part highlighted. Nothing is fetched again while you type — the
  list already loaded for that parent is filtered in the browser. A bare drive
  root (`D:\`) now lists its folders too; it previously sent `D:` to the Hub,
  which is not an absolute path on Windows and was rejected. Paths shown in the
  subfolder section are no longer repeated under Favorites or History.


- **The Settings button shows the same open/close chevron as Usage and Hub.** It
  was the only button in that header group without one, so nothing on screen
  said it toggles a panel.

- **A PWA launched from the iOS home screen no longer opens to an
  `unauthorized` JSON body.** A cold launch sent `GET /` with neither token nor
  cookie and then sat on the 401 response, and it reproduced immediately after a
  full quit, so elapsed time was not the cause. Three things overlapped: the
  manifest had no `start_url`, so the launch URL was whatever the address bar
  held after the token had been stripped from it; the auth cookie was
  `SameSite=Strict`, which does not ride a top-level navigation that starts
  outside the browser; and the 401 body was JSON, so no front-end code ran to
  recover with the token saved in `localStorage`. The cookie is now
  `SameSite=Lax` — CSRF on non-GET requests is enforced by the existing Origin /
  `Sec-Fetch-Site` check, not by the cookie attribute.

- **Opening a session on a phone no longer raises the keyboard over the
  transcript.** Focus was returned to the composer both when a session was
  activated and whenever the field lost focus, so on a phone the soft keyboard
  covered the lower half of the screen and there was no way to leave the field
  to read. At 720px and below both focus paths are disabled; on a desktop the
  composer is still focused the moment a session opens, as before.

- **Reopening the send-history modal no longer loses older sends.** For
  transcript-backed providers the restore path cleared the whole chat history
  and rebuilt it from a windowed API, so anything already picked up by live
  tailing that had since fallen outside the window was gone. The clear now
  happens only for providers without transcript dedup; transcript-backed
  sessions merge into the existing dedup path instead.
### Security
- **"Revoke all access" now disconnects dashboards that were already connected.**
  Revoking rotated the token and PIN sessions but left open WebSocket
  connections attached, so a browser that had the old dashboard open could keep
  sending input and receiving output until it reconnected. UI registration,
  the receive loop, broadcasts, and the queued-input path are now tied to an
  authentication generation; a successful revoke advances it and closes every
  existing UI connection. Wrapper connections are untouched, so running CLIs
  are not interrupted (`internal/hub/auth_handlers.go`, `server.go`,
  `ui_broadcast.go`).
- **Files save compares the base mtime at full precision.** The conflict check
  truncated both sides to whole seconds, so an external edit made in the same
  second as the dashboard's last read was silently overwritten. The 409
  response also carries the current mtime at full precision
  (`internal/hub/files_save.go`).
- **A failed multi-file move no longer overwrites files while rolling back.**
  Rollback used a plain rename, so a file another process had just created at
  the original location was replaced. Rollback now uses the same no-replace
  rename as the forward move; on a collision both files are kept and the
  result names where the moved data remains (`internal/hub/files_move.go`).
- **Folder-limited auto-approval rules added from the dashboard now match the
  folder literally.** The working directory was stored as a raw regular
  expression, so `C:\work\project` never matched on Windows while `/work/app`
  also matched `/work/application`. The dashboard now stores an anchored,
  escaped pattern; hand-written `working_dir` regexes in the YAML are unchanged
  (`internal/autoapproval/policy.go`, `internal/hub/approval_batch.go`).
- **One approval, one keystroke.** Concurrent one-tap, batch, and auto
  approvals of the same prompt could each send their own answer to the CLI,
  because the send and the consume/commit step were not held under one
  reservation. The reservation now spans send through commit for the same
  signature, candidate, generation, and wrapper; a second answer for the same
  prompt is not sent, while a clean send failure can still be retried
  (`internal/hub/approval_action.go`).
- **Write redirects and branch mutations are no longer classified as low
  risk.** `cat x > file` and `git branch -D name` started with a read-only
  prefix and slipped into low-only batch and auto approval. Unquoted output
  redirects and branch create/delete/move now classify as mid; quoted or
  escaped `>`, `2>/dev/null`, and `2>&1` stay read-only
  (`internal/approval/summary.go`, `internal/autoapproval/policy.go`).
- **The delete API rejects the workspace root reached through a symlink or
  junction alias.** The root guard compared a resolved path against the lexical
  root, so passing the real path while the session's cwd was an alias removed
  the root itself. Root protection now compares canonical paths and file
  identity, and refuses the operation when the identity cannot be resolved
  (`internal/hub/files_delete.go`).
- **The child spawn confirmation now shows what the child is being granted.**
  The dialog named only role, provider, model, working directory, and prompt, so
  approving a codex child silently granted `--sandbox danger-full-access
  --ask-for-approval never` (and a bypass-permissions equivalent on the other CLIs)
  whenever `orchestration.child_full_bypass` was left at its default. The Hub now
  sends the effective settings per provider — computed by running the same code the
  spawn uses, so the dialog cannot drift from it — and the dialog updates them when
  the approver switches provider. No permission changed; only what you are told
  before you approve. Relay children skip this confirmation by design and are
  unaffected.
- Cap pending spawn confirmations per parent and across the Hub using the existing
  orchestration limits. Requests over either cap return HTTP 429 without creating
  a confirmation or broadcasting it, while same-role replacement and late human
  decisions remain available.
- Apply the common 1 MiB JSON body limit to `/api/approval/batch` so oversized
  approval and auto-rule requests are rejected before any side effect.
- Docker builds now exclude credentials, local AI state, worktrees, logs, and
  transcripts from the build context. Base images, the Whisper source commit,
  provider CLI versions, and Cursor archives are pinned and checked before use;
  the provider CLIs are installed from a tracked npm lockfile.
- Reject `hub.trusted_networks` CIDRs wider than `/24` (IPv4) / `/64` (IPv6) as
  a config error. Existing configs with a wider entry now fail at startup with
  an error naming the entry; use `hub.allowed_hosts` with the token for wider
  private ranges such as a whole tailnet.
- Extend the outside-roots secret-file read denylist with more
  credential-bearing names (`kubeconfig`, `.pgpass`, `.my.cnf`, `.s3cfg`,
  `.boto`, `.dockercfg`, `secrets.yaml` / `.yml` / `.json`) and
  directory-scoped pairs (`.kube/config`, `.docker/config.json`,
  `.aws/config`, everything under `.gnupg/`).
- `findGitRoot` no longer adopts a home directory that happens to be a git
  repository as the git root, so Files API scopes and relay worktree bases stay
  at the working directory instead of expanding to the whole home.
- Auto-approval hard-blocks now cover `find` side-effect options
  (`-exec` / `-execdir` / `-ok` / `-okdir` / `-delete`) and command
  substitution (`$(...)`, backticks), which could previously pass the low-risk
  gate behind a broad user rule.
- The startup banner and the remote access settings panel now point out when
  `allowed_hosts` / `trusted_networks` are configured without a remote PIN.
  The PIN itself remains optional.
- The custom notify-sound upload now rejects the file whenever the sniffed
  content type is not `audio/*`, even if the client's `Content-Type` header
  claims otherwise. The previous fallback that trusted the header when
  sniffing failed reopened the polyglot-container path the sniff check was
  meant to close.
- Avatar uploads are now sniffed and restricted to PNG/JPEG/GIF/WebP; any
  other binary, including SVG (script-embedding risk), is rejected with
  HTTP 415. Previously the upload endpoint stored whatever bytes were sent
  with no content-type check.
- The local avatar is now served from `/api/avatar` without the Hub token in
  the URL query string; the endpoint already required the existing
  token/cookie guard, so the change only stops the token from leaking into
  browser history, referrers, and logs via `/api/info` and the settings UI.
- Add `orchestration.child_full_bypass` (default `true`, matching prior
  behavior) so orchestration children can opt out of the automatic
  bypass-permissions / `RiskConfirmed` defaults applied on spawn.
- **Relay child admission now reserves the shared session budget atomically.**
  Concurrent relay starts can no longer pass separate snapshots and exceed
  the per-parent or global child limit. The reservation covers ordinary
  orchestration spawns, pending confirmations, relay resume, timeout retry,
  and strong escalation, and is released when preparation or launch fails.
- **Worktree-backed child and relay reuse now verifies its identity.** Before
  reusing a directory, the Hub checks the parent Git common directory, the
  registered worktree path, and the recorded branch. A manually changed
  branch, unregistered directory, or worktree from another repository stops
  spawn or resume while preserving the user's checkout and files.
- **Reading a file outside the allowed roots no longer hands over modern SSH
  private keys or credential files.** The deny rule for key files matched only
  the `id_rsa` prefix, so `id_ed25519` — the default `ssh-keygen` output for
  years now — along with `id_ecdsa` and `id_dsa` went straight through. Files
  that mix settings and credentials in one place were not covered either. The
  check now recognises every default OpenSSH key name and additionally denies
  `.netrc`, `_netrc`, `.npmrc`, `.pypirc`, `.git-credentials`, `.htpasswd`,
  SSH authorization and host-key records. Files inside the allowed roots are
  unaffected (`internal/hub/files_scope.go`).

- **Bug reports could carry three of this tool's own secrets through
  redaction.** The key-value matcher listed finished key names (`api_key`,
  `auth_token`, `client_secret`, …), so `auth_cookie_secret`, `remote_pin_hash`,
  and `vapid_private_key` did not match and their values survived. Collection
  itself is allowlisted and never reads these, so the exposure was limited to
  attached session and hub logs. Redaction now matches on the trailing word, and
  `key` / `hash` only count when preceded by a secret-ish qualifier, so
  `cache_key` and `commit_hash` stay readable (`internal/report/redact.go`).

- **The release workflow no longer runs third-party code in the same process as
  the publishing credential.** GoReleaser's step carries a token that can push to
  the Homebrew tap and the winget fork, and its `before` hooks ran the web
  dependency install and a tool install in that same environment. Those hooks now
  run in an earlier step with no credentials, and GoReleaser is invoked with
  `--skip=before` (`.github/workflows/release.yml`, `.goreleaser.yaml`).

## [0.7.0] - 2026-08-15

### Added
- **The Hub can now be started and stopped from a tray icon on Windows.**
  `setup` used to leave two shortcuts on your desktop — one to start the Hub and
  one to stop it — and that split was the only real complaint left after
  packaging this as a desktop app was ruled out. `many-ai-cli tray` runs a small
  resident process whose menu has three entries: open the Hub (starting it first
  if it is not running), stop the Hub, and quit the tray. It is a tray icon, not
  a window: the UI still opens as a tab in your default browser, and no OS-level
  notifications are added. `setup` now creates a single **"Many AI Hub"**
  shortcut pointing at it. Existing "Start" and "Stop" icons are left alone and
  keep working — `setup` reports that it found them and lets you delete them
  yourself. The tray lives in its own process rather than inside `serve`, so it
  survives stopping the Hub; the Win32 calls go through `x/sys/windows` with no
  cgo, keeping `CGO_ENABLED=0` intact for every release target
  (`internal/tray/`, `internal/setupcmd/setup_windows.go`).
- **Prompt templates can be reordered by dragging.** Each row in the template
  palette has a grip on the left; drag it to move the template, and the order
  is saved as `user_prefs.templates` so it follows you across browsers and
  devices. The drag is implemented with pointer events rather than HTML5
  drag-and-drop, so it works with a finger or pen as well as a mouse, and the
  list auto-scrolls while you hold near its top or bottom edge. With the grip
  focused, `↑` / `↓` move the template one step for keyboard and assistive
  technology use. Reordering is disabled while the search box has text, because
  the position of a dragged row relative to filtered-out rows is undefined
  (`web/src/app/prompt-templates.ts`).
- **A toggle decides what picking a prompt template does.** The template
  palette above the input bar now has a **Send on select** switch: off (the
  default, and the previous behavior) drops the template into the input box so
  you can edit it first; on sends it immediately through the normal send path.
  A one-line note under the switch states which mode is active. The setting is
  stored server-side as `user_prefs.template_send.immediate`, so it follows you
  across browsers and devices (`web/src/app/prompt-templates.ts`,
  `internal/config/config.go`).

- **Worktree isolation is reachable from the spawn panel.** Running an ordinary
  session in its own git worktree already existed but could only be turned on by
  hand-editing `user_prefs.spawn.worktree_auto` in `config.yaml`, so in practice
  nobody found it. The spawn panel now has a **Run this session in a dedicated
  git worktree** checkbox, with a note that appears while it is ticked warning
  that untracked files such as `node_modules` and `.env` are not carried into the
  new checkout. The choice is remembered as `spawn.defaults.isolate_worktree`.
  The checkbox only ever adds isolation: leaving it unticked omits the field so a
  `worktree_auto: true` in `config.yaml` keeps working as the default
  (`web/src/index.html`, `web/src/app/spawn-panel.ts`, `web/src/i18n/*.json`).

- **`doctor` now reports whether the session log is actually being written.**
  With `log.session_enabled` on, the new check opens the newest `.log` through a
  file handle and reports how many bytes it holds, so "enabled but empty" is
  distinguishable from "nothing written yet". The size is read through the handle
  rather than the directory entry on purpose: on Windows the size and
  last-modified time of a file another process is still writing reach the
  directory listing only after a delay, and during that window Explorer, `dir`
  and `Get-ChildItem` show 0 bytes with the timestamp frozen at creation. When
  the two disagree the check prints both and states that this is not a failure —
  the appearance was diagnosed as a logging bug on 2026-08-14 when the logs were
  in fact intact (`internal/doctor/doctor.go`,
  `internal/sessionlog/sessionlog.go`).

- **`doctor` now tells you if a session left something behind in your git
  repository.** This release already asks you to check your repositories for a
  committed `opencode.json` or a stranded approval-rules block in `AGENTS.md`;
  this is the means to do it. Run `many-ai-cli doctor` inside the repository and
  it classifies each artifact as tracked by git, present only in the working
  tree, or absent, and prints nothing at all in the last case — a clean
  repository gains no output. Tracked artifacts are the ones that matter, since
  `.gitignore` has no effect on a file git already follows, so the check names
  the `git rm --cached` needed to undo it. A committed `"permission": {"*":
  "allow"}` is reported as a failure rather than a warning, because it disables
  the approval prompt for anyone who clones the repository. Tracked status is
  read from the git index rather than from disk, so a running opencode session
  rewriting its own `opencode.json` is not mistaken for residue, and a live lock
  holder suppresses the working-tree report entirely. The search for the
  approval-rules block uses the pre-rename `any-ai-cli:approval-rules` needle,
  which is a substring of the current marker and therefore matches blocks left by
  either generation — searching for the current name alone makes older residue
  look like zero hits. The check is skipped without error when git is missing or
  the directory is not a repository (`internal/doctor/residue.go`).

### Changed
- **Task-completion notifications are now on by default — but only if you already
  set up somewhere to send them.** The README says many-ai-cli tells you the moment
  a session stops, but the completion notification sat behind two layers of opt-in
  and never fired with stock settings. `user_prefs.done_summary_notify.enabled` is
  now a tri-state: if you have touched the toggle, your choice stands, on or off. If
  you have not, the Hub turns it on when you already have somewhere to deliver to —
  a Web Push subscription, or at least one `notify.backends` entry. **If you have
  neither, nothing changes**: no new notifications, because there is nowhere to send
  them. The settings toggle reports the effective state rather than the stored one,
  so it cannot show "off" while notifications are going out
  (`internal/hub/done_summary.go`, `internal/config/config.go`).
- **The OpenCode slash-command list gained the 12 commands it was missing.**
  Checked against the opencode 1.18.18 binary: `/agents`, `/debug`, `/diff`,
  `/mcps`, `/move`, `/org`, `/skills`, `/slash`, `/status`, `/variants`, `/warp`
  and `/workspaces` are built into the TUI but were absent from the picker. Nothing
  was removed — the nine entries that are not TUI built-ins (`/compact`, `/export`,
  `/init`, `/redo`, `/share`, `/undo`, `/unshare`, `/details`, `/thinking`) exist in
  the binary as `session.*` commands, registered through a different path, so they
  stay (`resources/slash-commands/opencode.md`).
- **Building from source now needs Go 1.25.13.** The `go` directive in `go.mod`
  moved up one patch release to pick up fixes for five standard-library
  vulnerabilities that this code reaches: `net/url` (GO-2026-6218), `crypto/tls`
  (GO-2026-6090), `net/http` (GO-2026-6089 and GO-2026-5026) and `encoding/asn1`
  (GO-2026-5972). Released binaries are unaffected — they are built by CI, which
  reads the same file. With the default `GOTOOLCHAIN=auto` the newer toolchain is
  fetched automatically, so no manual install is needed.
- **The approval-corrupt dump was removed.** The instrumentation that saved raw
  PTY bytes whenever an approval marker looked corrupt has served its purpose:
  three separate causes were found from its output and fixed. Keeping it meant
  continuing to write input-derived bytes to disk, which is not worth the
  remaining diagnostic value. If a fourth cause turns up, it can be reintroduced
  with a fresh expiry (`internal/hub/approval_corrupt_dump.go`, removed).
- **An answered approval is now remembered in one place instead of three.** The
  browser used to decide "have we already answered this?" with three separate
  pieces of state that disagreed with each other: a signature that expired on a
  5–10 second timer, a hash of the whole marker block that never expired at all,
  and a question-text key used only by the manual dismiss button. Each had its
  own idea of what counts as the same question, and the gaps between them are
  where answered prompts came back — the timer one lapsed while a redrawn block
  was still on screen, and the permanent one could bury a question the agent
  genuinely asked again. All three are gone. What remains is the candidate key
  plus the source generation: the key is built from the provider, the approval
  kind, the normalized question and the option numbers and send strings, so a
  redraw that shifts labels, padding or box rules resolves to the same
  candidate, while a new live prompt boundary produces a new generation and an
  intentionally repeated question is shown again. The identity logic moved out
  of `state.ts` into `approval-answered.ts`, which touches no DOM and is covered
  by 14 regression tests (`web/src/app/approval-answered.ts`,
  `web/src/app/approval-answered-fixtures.ts`, `web/src/app/approval.ts`).
- **Release workflows now pin third-party Actions to immutable commit SHAs.**
  The npm credential is also limited to the publish step; other release steps
  receive only a boolean availability flag (`.github/workflows/*.yml`).
- **The template list now keeps the order you set instead of sorting by usage.**
  Previously the palette sorted by how often each template had been picked, so a
  manually chosen order would be undone by the next selection. Templates are now
  listed in stored order, newly added ones go to the bottom, and the per-template
  `frequency` counter is gone from the client, the server struct, and the
  user-prefs mirror. Picking a template no longer writes to the server at all.
  Existing `frequency` values in `config.yaml` are ignored and dropped on the
  next save (`web/src/app/prompt-templates.ts`, `web/src/app/user-prefs.ts`,
  `internal/config/config.go`).

### Fixed
- **Turning the task-completion notification toggle on or off wiped every other
  preference.** `PUT /api/user-prefs` replaces the whole object, and this toggle
  sent only its own field, so templates, session order, cwd history and favourites
  were all reset to empty on each click. It now reads the current preferences,
  merges its one field and sends the whole thing back — the same read-modify-write
  the token status bar toggle already used (`web/src/app/settings.ts`).
- **The approval bar's background was see-through, so terminal output showed
  through the text.** When the bar became an overlay it kept the translucent
  `rgba(245,158,11,0.04)` fill it had while it was part of the normal flow, and
  the PTY output underneath bled into the approval text. The fill is now opaque
  (`color-mix(in srgb, var(--warn) 5%, var(--bg-elev))`), which keeps the warning
  tint without letting anything through. Making the bar semi-transparent is not
  an acceptable fix here — the whole point of the overlay is that the question
  stays readable (`web/src/styles/approval.css`).
- **A slash command picked from the picker was sent with a trailing space, and
  OpenCode ran it as a prompt instead of a command.** Confirming a suggestion
  inserts `command + " "` so you can keep typing arguments, but OpenCode's TUI
  only opens its command list while the line starts with `/` and contains no
  space up to the cursor (checked against the opencode 1.18.18 binary). With the
  space still attached the list never opened, Enter fell through to an ordinary
  send, and `/models` reached the model as plain text. A trailing space is now
  stripped from single-line slash commands before sending — none of the six
  wrapped CLIs give one meaning — and `/models` was added to the commands that
  send immediately on selection, so it matches how `/model` behaves for Claude
  (`web/src/app.ts`).
- **Approval panels were still being withheld over the TUI's own frame lines.**
  The corruption check treats box-drawing characters inside a marker block as
  proof that the composer frame was redrawn over the text — the approval format
  forbids rules and tables, so a rule in the block cannot have come from the
  model. That reasoning does not hold for a line made of nothing but rules and
  spaces: it is the frame itself, landing in the middle of the block in the
  Hub's VT mirror rather than overwriting anything. Replaying all 107 recorded
  `approval-corrupt` dumps (2026-08-08 to 08-14) at their recorded mirror size
  showed 13 of the 36 remaining `box_rule` blocks contained rules only in that
  shape, and every one of them was structurally intact once those lines were
  set aside — 15 of the 16 offending lines were exactly `vt_cols` wide, and none
  of them sat at the start or end of a block. Lines that are only rules are now
  skipped, while a rule that overwrites an option label is still caught. On the
  same corpus this turns 12 more blocks into panels; for the dumps recorded
  after the v0.6.0 mirror fixes, `box_rule` halves from 16 to 8
  (`internal/hub/approval_marker_verdict.go`).
- **An approval panel from one session could stay on screen after switching to
  another.** `#action-bar` is a single shared DOM node and records which session
  painted it in `dataset.approvalSessionId`, but nothing removed it on a session
  switch: `detectApproval` has many early returns and none of them cleared the
  bar first. If the session you switched *to* was also waiting for approval, the
  repaint check saw a bar that was visible and populated, decided no repaint was
  needed, and left the previous session's question on screen. Answering what
  looked like the current session's question sent the choice to the other
  session. Ownership is now the deciding factor in both places that ask the
  question — the switch clears a panel owned by someone else before detection
  runs, and the repaint check treats a foreign owner as a reason to repaint. The
  release drops only the DOM: the previous session's approval state and its Hub
  hint survive, because that question is still unanswered and must come back when
  you switch there again (`web/src/app/approval-owner.ts`,
  `web/src/app/approval.ts`, `web/src/app/session-list.ts`).
- **Agent Chat prime no longer advances the cursor before tail-page decoding is
  committed.** When the selection deadline expires, the Hub keeps the safe
  retry cursor so existing tail records cannot be skipped
  (`internal/hub/agent_chat_parse.go`, `internal/hub/agent_chat_handler_test.go`).
- **Managed Whisper releases now embed the verified Windows VC++ runtime.** A
  Windows release-preparation job fetches Microsoft-signed DLLs and the
  GoReleaser job fails closed if the verified payload is absent
  (`.github/workflows/release.yml`).
- **Approval panels were withheld for questions the CLI had actually asked.**
  Two independent defects in the Hub's VT mirror made structurally sound marker
  blocks look corrupt, so the panel was dropped and you got the "approval
  withheld" banner instead, with the question left sitting unanswered in the
  terminal. Replaying all 138 recorded `approval-corrupt` dumps (2026-08-06 to
  08-13) through a mirror of the recorded size reproduced 132 of them, ruling out
  a transient desync and pinning both causes:
  - **Wide characters advanced the cursor by one column instead of two.**
    `writeRune` incremented `col` by 1 for every rune, so a line of Japanese left
    the mirror's cursor at half the real terminal's column, and the composer's box
    rule survived on the right-hand side of the line — landing inside option
    labels and tripping the `box_rule` verdict. The mirror now measures East
    Asian Wide / Fullwidth and `Emoji_Presentation` runes as two columns and
    combining marks and variation selectors as zero, and renders the
    wide-continuation sentinel out of both `Lines()` and the scrollback push
    (`internal/hub/vt_buffer.go`).
  - **Extraction fused an older redraw with the current question.** TUIs redraw
    while scrolling, so a half-drawn generation of the same block stays in the
    scrollback; 72 of the 74 `marker_leak` records had the stale open marker
    there. `extractApprovalMarkerBlock` meant to take the newest block, but its
    non-greedy regex still started at the *first* open marker, producing a block
    that straddled two generations and therefore carried an open marker inside
    itself — the exact shape `classifyApprovalMarkerBlock` rejects. It now takes
    the last close marker and the last open marker before it
    (`internal/hub/approval_marker.go`).

  Together these turn 93 of the 138 recorded corruptions into panels that render
  normally. The remaining 45 — 32 originally judged `box_rule`, 10 `marker_leak`,
  3 `duplicate_option` — are not explained by either cause and are still
  suppressed.
- **`.git-worktrees/` was not ignored by git.** Normal-session worktree isolation
  creates its checkouts in `<repo>/.git-worktrees/`, but `.gitignore` only
  covered `.many-ai-cli/`, which is the orchestration path. Turning isolation on
  therefore left an untracked directory inside the parent working tree
  (`.gitignore`).
- **The v0.5.0 entry below documented a worktree path that was never used.** It
  said normal-session worktrees live under `.many-ai-cli/worktrees/normal/<label>/`;
  the implementation has always placed them in `<repo>/.git-worktrees/<label>-<timestamp>`
  on a `many-ai/…` branch. The entry has been corrected.
- **A failed spawn dumped the raw JSON error body into an alert.** The spawn
  panel showed `alert(t('spawn_failed') + await res.text())`, so a rejected
  launch surfaced `{"ok":false,"error":…,"detail":…}` verbatim. Failures now
  render the `detail` alone, and a `worktree_error` — the case you hit by
  ticking worktree isolation on a directory that is not a git repository —
  gets a written explanation instead (`web/src/app/spawn-panel.ts`,
  `web/src/i18n/*.json`).
- **Closing a session did nothing when the wrapper had just reconnected.** The ×
  on a session card drops the session from the Hub and closes the wrapper's
  WebSocket, and the wrapper decided from that bare EOF alone whether you meant
  to stop the session or the connection had merely dropped. Within the
  ten-second `postReattachGuard` that guess falls to "dropped", so the wrapper
  reconnected two seconds later and the card returned; pressing × again landed
  inside a fresh guard window, so it never stopped. Codex sessions ran into this
  routinely because a full PTY output queue (`pty_output_queue_full`)
  disconnects and reattaches on its own — one session did so three times in
  eight minutes on 2026-08-13. The Hub now sends an explicit `session_dismissed`
  frame before closing the socket and the wrapper terminates its PTY on receipt,
  so intent is transmitted rather than inferred (`internal/proto/messages.go`,
  `internal/hub/server.go`, `internal/wrapper/wrapper.go`). Shortening the guard
  was rejected: it would reinstate the 2026-07-20 defect where a plain EOF just
  after a reattach killed the wrapped CLI. Older wrappers ignore the unknown
  frame and keep the previous behaviour.
- **A killed opencode session no longer leaves its `opencode.json` behind for
  good.** The wrapper writes `{"permission":{"*":…}}` into the session's working
  directory and restores the file when the session ends, but a killed process
  never runs that cleanup. The next session in the same directory then read the
  leftover as the "original" and wrote it back on exit, so the override became
  permanent — including the `allow` that orchestration children write, which
  silences approval prompts for anyone who clones the repository. The exclusive
  lock now carries the rollback state (what the file was, and what this session
  wrote), and a session that takes over a stale lock restores the leftover
  before touching the file again; a file that changed after the dead session is
  left alone. If you ran opencode sessions through the Hub before this release,
  check whether `opencode.json` was committed to any of your repositories
  (`internal/wrapper/opencode_config.go`,
  `internal/wrapper/opencode_config_test.go`, `.gitignore`).
- **A killed Hub no longer leaves its approval-rules block in your project's
  `AGENTS.md`.** The block the Hub appends for `copilot` / `cursor-agent` /
  `grok` sessions is removed on graceful shutdown, but the list of files it had
  been injected into lived only in memory — so killing the Hub stranded the
  block in the repository, where nothing would ever remove it and an
  `git add -A` could commit it. The list is now kept in
  `~/.many-ai-cli/approval-rule-targets.json`, and the Hub clears any leftover
  block at startup, before the first session connects; a reconnecting session
  gets the block injected again through the normal path. Files it cannot clean
  stay on the list for the next start, and a list that fails to parse is
  reported and ignored rather than acted on. If you ran Hub sessions before this
  release, check your repositories' `AGENTS.md` for a stranded block
  (`internal/hub/approval_rules_state.go`, `internal/hub/approval_handler.go`,
  `internal/hub/server.go`).

## [0.6.0] - 2026-08-11

### Added
- **Turn-by-turn diff review in the Review tab.** A new **Scope** selector
  lists "Uncommitted changes (vs HEAD)", "Last turn", and every completed turn
  of the session, so you can see exactly which files the AI touched in one
  turn instead of everything accumulated since the last commit. A turn is
  bounded by your confirmed input and the session's completion summary, and
  the diff is computed between two throw-away Git trees, so untracked files
  are included. Snapshots live in memory only — at most 100 per session,
  discarded when the Hub restarts. When a turn finishes having edited files, a
  card above the action bar shows `Turn #n: N files edited` with `+added` /
  `-removed` counts and a **Review** button that opens the tab already scoped
  to that turn. Adds `GET /api/git-turns` and `GET /api/git-turn-diff`
  (`internal/hub/git_turns.go`, `web/src/app/review-view.ts`).
- **In-browser folder picker for the spawn panel's Browse button.** Where the
  OS-native folder dialog cannot help you, Browse now opens a folder browser
  inside the Hub UI, walking the Hub host's filesystem through
  `/api/list-subdirs`. It is used automatically when `/api/info` reports
  `env_kind: remote` (a native dialog would have opened on the server,
  invisible to you) and as the fallback when the native picker fails or is
  missing (Linux without zenity/kdialog) — that case previously produced only
  an error toast (`web/src/app/spawn-panel.ts`).
- **A dismissible banner now explains why an approval panel was withheld.**
  Structurally broken marker blocks were suppressed silently, leaving you
  waiting for an approval that never appeared with no way to tell why. The
  banner names the reason, offers a **↻ Re-detect** button that rescans the
  browser's own terminal buffer, and is throttled so repeated suppressions do
  not stack up. Adds the `approval_marker_suppressed` WebSocket message
  (`internal/hub/approval_marker.go`, `web/src/app/approval-ui.ts`, ja/en/vi
  strings).
- **Clear buttons for the working-directory history and favorites** in the
  spawn panel's `cwd` dropdown, each with a confirmation
  (`web/src/app/spawn-panel.ts`).
- **The Chat pane now reads the CLI's own structured transcript instead of
  scraping the terminal.** Chat text used to be assembled from PTY output by
  committing whatever had arrived after 1.5 seconds of silence — but Claude and
  Codex repaint their spinner several times a second, so that pause almost
  never happened and redraw frames landed in the database as independent
  messages. Roughly 60–65 % of stored AI messages were shorter than 25
  characters (`Reticulating…`, `✶9`, `759.7k ↓8`), and longer ones carried
  status bars and input-box borders inline. The Hub now parses Claude's
  `~/.claude/projects/<slug>/<uuid>.jsonl` and Codex's
  `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` directly, separating assistant
  text from thinking blocks and tool calls, and tails them for live updates
  over `GET /api/agent-chat` plus a WebSocket feed. Thinking and tool calls are
  kept rather than dropped: both are collapsed by default with a header toggle
  to expand them. The session is bound to its transcript deterministically by
  injecting `claude --session-id`, falling back to nearest-match for providers
  that do not accept one. PTY-derived AI messages are no longer accumulated in
  the session database for the providers that have a transcript
  (`internal/hub/agent_chat_parse.go`, `internal/hub/agent_chat_handler.go`,
  `internal/wrapper/claude_session.go`, `web/src/app/chat-history.ts`).
- **Live workflow progress, computed by the Hub instead of each browser.** The
  Hub parses every session's VT mirror in Go and broadcasts progress — agents
  done/total, elapsed time, and the agent tree — as a new `workflow_progress`
  message, sent on change plus a 7-second heartbeat. For Claude it also tails
  `journal.jsonl` for the authoritative completion count, reading only the
  `type` / `agentId` metadata: result bodies are never held, logged, forwarded
  or persisted. The browser prefers the Hub's numbers and falls back to its own
  local VT parser. The UI gains elapsed time, a background-waiting count, a
  completion ledger (capped at 200 entries) and a mini progress bar on each
  sidebar card, in all three languages. Completion can raise a Web Push
  notification. Two new settings: `workflow.journal_enabled` (default on) and
  the `workflow_completion_notify` user preference (default off)
  (`internal/hub/workflow_scan.go`, `internal/hub/workflow_journal.go`).
- **OpenCode can be launched with approvals turned off.** The spawn panel shows
  a "launch with everything allowed" option for OpenCode, which sends
  `permission_mode` and makes the wrapper add `--auto` alongside the
  `opencode.json` permission rules the Hub already writes. The option is
  reflected in the spawn risk summary so an unattended full-allow session is
  not started silently (`internal/hub/spawn_handler.go`,
  `internal/hub/spawn_risk.go`, `internal/wrapper/wrapper.go`,
  `web/src/app/spawn-panel.ts`).
- **A banner now warns when the Hub is running an outdated binary.** Replacing
  the executable does not affect a Hub that is already running, so after a
  rebuild the dashboard could keep showing behaviour from the old build — in
  one measured case for nearly five hours, making an already-fixed approval bug
  look unfixed. The Hub re-evaluates staleness on every `/api/info` response
  and pushes `binary_stale` to all connected UIs only when the state changes,
  so an open dashboard gets the banner as soon as the next session is started.
  Recovery is broadcast too, so the banner cannot stick. There is no polling
  loop: the added cost is one `os.Stat` per `/api/info`, with no extra
  goroutine or timer, since only developers ever swap the executable
  (`internal/hub/server.go`, `web/src/app.ts`).
- **A ✕ close button in the Review tab header,** next to ↻, so the tab can be
  closed from where the diff is being read instead of only from the tab bar
  (`web/src/app/review-view.ts`, `web/src/app/files-view.ts`).
- **The turn-completion card can be dismissed,** with a ✕ button and automatic
  removal when the next command starts, including cleanup on turn renumbering
  and session deletion (`web/src/app/review-view.ts`).
- **Individual entries can be deleted from the `cwd` history dropdown,**
  keeping the favorites list in sync and preserving the current filter text
  across the redraw (`web/src/app/spawn-panel.ts`).

### Changed
- **Breaking: sending a message in a Git working tree now takes a Git snapshot
  before the input reaches the CLI.** The Hub runs `git read-tree` +
  `git add -A` + `git write-tree` against a temporary index, so your real
  staging area is never modified — but loose blob and tree objects for every
  changed and untracked file are written into the repository's object database
  twice per turn and remain there until `git gc`. The pre-input snapshot is
  synchronous, so submitting is briefly blocked while it runs (5 s timeout,
  after which the turn is simply not recorded). This happens for every session
  whose directory resolves to a Git repository, whether or not the Review tab
  is open, and there is currently no config key to disable it
  (`internal/hub/git_turns.go`, `input_gate.go`, `done_summary.go`).
- **Breaking: a session's PTY size is now driven by exactly one browser view.**
  Resize authority is claimed by the view that registers with the session
  active, activates it in the session list, or types into it; `pty_resize`
  from any other connected UI is ignored. When ownership transfers, the new
  owner's last known size is applied once, and when the owning view
  disconnects the next resize from a remaining view takes over
  (`internal/hub/server.go`, `ui_broadcast.go`, `web/src/app/session-list.ts`).
- **Suggested commit messages are now built around the file with the largest
  change,** weighed by `git diff --numstat HEAD` (untracked files by line
  count; binaries and files over 1 MiB counted as zero), instead of the first
  entry in the status list. A small new file that happens to export a type no
  longer hijacks the subject. Analysis also covers TypeScript/JavaScript
  (`.ts` / `.tsx` / `.js` / `.jsx` / `.mts` / `.mjs` / `.cjs`) and Python in
  addition to Go — exported functions, consts, classes, types and interfaces,
  Express-style and decorator-based routes, and i18n keys under `locales`
  (`internal/hub/git_commit.go`).
- **Links inside AI output now ask before opening.** Clicking a URL in the
  Chat pane or the Grok conversation viewer shows a confirmation with the full
  destination, and only `http` / `https` targets are opened
  (`web/src/app/util.ts`, `chat-history.ts`, `grok-chat-viewer.ts`).
- **New-device security notifications no longer fire on every browser update.**
  The device fingerprint uses a coarse browser-brand/OS bucket instead of the
  raw User-Agent, and proxied clients are identified by their Tailscale login
  (`internal/hub/pin_auth.go`).
- **The bundled Grok slash-command reference now follows Grok Build's official
  guide,** adding `/new`, `/history`, `/context`, `/session-info`, `/fork`,
  `/rewind`, `/effort`, `/always-approve`, `/auto`, `/multiline`,
  `/compact-mode`, `/vim-mode`, `/minimal`, `/fullscreen`, `/plan`,
  `/view-plan`, `/copy`, `/rename`, `/home`, `/quit` and their aliases
  (`resources/slash-commands/grok.md`).
- `many-ai-cli doctor` now waits up to 3 seconds (was 1) for each provider's
  `--version`, so slow-starting CLIs are reported with their version instead
  of the bare name (`internal/doctor/doctor.go`).
- **A failure while syncing the winget fork no longer aborts the whole
  release.** The release job refreshed the `winget-pkgs` fork from upstream
  before GoReleaser ran, so that the generated manifest PR would branch from an
  up-to-date base. That step was fail-fast and sat ahead of GoReleaser, which
  meant a problem affecting one distribution channel could — and did — prevent
  the GitHub Release itself from ever being created. It now logs a warning and
  continues; the only degradation is that the winget PR may branch from a stale
  base, which does not affect the GitHub Release, Homebrew or npm. It stays
  ahead of GoReleaser, because moving it after would leave every release
  branching from a fork one version out of date
  (`.github/workflows/release.yml`).
- **Validate CI now also runs on pushes to `develop`.** The workflow only
  triggered on pull requests and pushes to `main`, so commits landing directly
  on `develop` reached tagging without ever passing the quality gate
  (`.github/workflows/validate.yml`).
- **Files preview no longer refuses to open documents that live outside the
  current repository.** Reading was previously confined to the session cwd, its
  git root, and the attachments/orchestration directories, with a narrow
  fallback for paths the user had typed into chat — so reference material kept
  next to a project (a `docs/` tree in a sibling folder, a recap note, a shared
  spec) came back as a bare HTTP 403. That boundary did not actually contain
  anything: the AI CLI itself runs as the same OS user and can read any file
  with its own tools, and a caller holding the Hub token can already spawn a
  shell in nearly any directory. Requests that arrive from a browser on the Hub
  host itself are now served without the allowed-roots check
  (`internal/hub/files_scope.go`). Files outside the project still come back
  flagged `readOnly`, so the editor stays disabled for them.
- **Logically remote callers keep the old, narrower scope.** Requests routed
  through tailscale serve, `trusted_networks`, or any reverse proxy — detected
  by `isLogicallyRemote`, the same split `/api/list-subdirs` already used — are
  still limited to the allowed roots plus paths the user referenced in their own
  chat input (`role='user'` only; AI output remains excluded).
- **Secret-like files are refused on every out-of-scope read.** Private keys
  (`*.pem`, `*.key`, `id_rsa*`), credential files (`*credentials*`), environment
  files (`.env`, `.env.*`), the Hub's own session-history database
  (`any-ai-cli.db` and its `-wal`/`-shm` siblings, which hold every chat
  transcript), and `~/.many-ai-cli/config.yaml*` (which stores the Hub token in
  plaintext — matched by prefix so that a hand-made copy of the file cannot leak
  the same token) are rejected even from the Hub host. The file tree no longer
  extracts a content summary for them either, so walking a directory cannot
  bulk-harvest the first bytes of each one. Paths inside the project keep their
  previous behaviour, so a repository's own `.env` still previews as before.
- **Writes and terminal launches are unchanged.** `files-save`, `files-create`,
  `files-mkdir`, `files-move`, `files-rename`, `files-delete-dir`, and
  `/api/open-terminal` still require the session cwd or git root, so a widened
  read scope cannot turn into an edit or a shell in an arbitrary directory.
- **Orchestration children accept Claude Code's cross-session messages instead
  of stalling on an approval dialog.** Claude Code v2.1.224 added
  [cross-session messaging](https://code.claude.com/docs/en/cross-session-messaging),
  where sessions reach each other over a per-session inbox socket. Its inbound
  default holds every message for approval when the *receiving* session bypasses
  permission prompts — and orchestration children always run with
  `bypassPermissions` (`applyChildApprovalDefaults`) while nobody is watching
  their terminal. A held message would have parked the child behind a dialog
  until `dialogExpiry` (five minutes by default) with nothing recorded on the
  board to explain the gap. Children now launch with `crossSessionInbound` set
  to `accept`. Conductors and hand-started sessions keep the default, since a
  human is watching those. The setting travels through the wrapper-owned temp
  settings file that already carried `statusLine`, so the shared
  `.claude/settings.local.json` is still never touched
  (`internal/wrapper/usage_hooks.go`, `internal/wrapper/wrapper.go`). It is
  omitted on native Windows, where the feature does not exist; sessions inside
  WSL 2 are Linux and do get it.
- **A bad `ollama` / `lm_studio` private-host setting no longer stops the Hub
  from starting.** Requiring `allow_private_hosts` (above) turned a
  misconfigured optional integration into a fatal startup error, taking down
  every session with it. The mismatch is now reported as a warning written to
  `hub.log` at startup and the Hub serves normally; only the model-list feature
  stays blocked (`internal/config/config.go`, `internal/hub/server.go`).
- **Six Cursor Agent commands were missing from the slash-command picker.**
  `cursor-agent.md` grouped aliases onto one row — `` | `/clear` / `/new` /
  `/new-chat` | ... `` — but the parser that reads these files cannot cross a
  backtick, so those rows matched nothing at all. `/clear`, `/quit`, `/open`,
  `/run-everything`, `/shell` and `/summarize` had never appeared in the picker.
  Every file is now one command per row, and `scripts/check-slash-commands.mjs`
  fails the build when a row does not parse, when the ordering breaks, or when a
  description carries markup the parser would strip
  (`resources/slash-commands/`, `.github/workflows/validate.yml`).
- **The bundled slash-command reference is rebuilt against the installed CLIs.**
  Earlier passes compared the reference against each vendor's documentation
  alone, which suggested deleting 27 Claude Code commands and 20 Codex commands
  — those pages simply do not list everything. Each command is now checked
  against the CLI's own executable as well, so presence is verified rather than
  inferred. Claude Code gains `/autocompact`, `/bug`, `/import`, `/list-agents`,
  `/plugins`, `/pr`, `/quiet`, `/save`, `/session`, `/settings`, `/share`,
  `/subtask`, `/test`, `/uninstall`, `/web` and `/why`, and loses
  `/work-with-pr`, which appears in neither source. Cursor Agent gains nine
  entries, Grok is rebuilt from xAI's command reference at 69 entries, GitHub
  Copilot gains `/permissions`, and OpenCode — which had shipped as an empty
  placeholder — now lists its 17 TUI commands. Codex needed no changes.
- **The spawn panel's model suggestions now cover the current model
  generation.** The list had stopped at Claude Opus 4.8 and GPT-5.5, so the
  whole Claude 5 generation and every GPT-5.6 variant were missing from the
  dropdown and had to be typed by hand. Anthropic entries gain Opus 5, Sonnet 5
  and Fable 5; the Codex list is rebuilt from the CLI's documented `--model`
  values including the GPT-5.6 Sol, Terra and Luna variants; the Cursor Agent
  list is regenerated from `cursor-agent --list-models` and now carries the
  Claude 5, GPT-5.6, Kimi K3, GLM 5.2 and Gemini 3.6 entries; the GitHub Copilot
  list is rebuilt from GitHub's published set of supported models, adding the
  Claude 5 family, the GPT-5.6 variants, Gemini 3.6 Flash, Grok 4.5 and the Kimi
  entries; and Grok drops two entries that its own binary does not know about —
  one of them was the product name rather than a model — in favour of the three
  it does. Like the slash-command reference,
  `resources/models/defaults.json` is fetched at run time from `main`, so this
  reaches existing installations without an upgrade.

### Fixed
- **An answered batch approval no longer reappears in the action bar.** After
  a terminal resize the Hub kept reading its VT mirror while it was still
  reflowing, and the TUI composer's frame rule overwrote the tail of an option
  label. The block kept both markers and an intact numbering, so it passed the
  corruption check, but its text — and therefore its signature — had changed,
  which slipped past both the consumed-signature and answered-marker guards.
  Marker extraction now honours the same resize debounce that native approval
  scanning already used, and a run of box-drawing characters inside a marker
  block (which `approval-rules.md` forbids, so it can only come from a redraw)
  is treated as corruption on both the Hub and the browser
  (`internal/hub/wrapper_loop.go`, `approval_marker_verdict.go`,
  `web/src/app/approval-parser.ts`).
- **Structurally broken approval marker blocks are no longer delivered.** When
  the Hub's VT mirror drifted from the real terminal, a block could keep both
  markers while losing option lines, producing a panel whose choices started
  at 3 or that had a single button — answering it sent a number the agent
  never offered. Such blocks are now suppressed without rewriting the dedupe
  signature, so the next intact block is still delivered
  (`internal/hub/approval_marker_verdict.go`).
- **An approval question you already answered no longer reappears.** When the
  fallback parser re-detected the same marker block, the cached options lost
  their marker identity, so answering never recorded the permanent suppression
  and an Ink/SIGWINCH redraw brought the panel back
  (`web/src/app/approval-parser.ts`, `approval-ui.ts`).
- **Input is no longer silently discarded while the Hub connection is down.**
  `sendText` now reports failure, and every caller — composer, quick commands,
  single and batch approval choices, multi-select answers, sequential
  questions, the free-text field, and the mobile approval sheet — checks it
  before clearing the input box, consuming attachments, hiding the action bar,
  or recording the approval as answered. A toast is shown and your text and
  selections stay untouched so the same input can be sent again after
  reconnecting.
- **Codex sessions no longer stop at an old frame in the terminal pane.**
  Codex and Grok use absolute cursor positioning for body text and full-frame
  redraws, and the cursor-hide filter was discarding those blocks as if they
  were status bars, so the pane stopped following the output and gaps appeared
  mid-line. Both providers now bypass the filter. As a trade-off, Codex status
  and `Working` lines are kept in the scrollback instead of being filtered out
  (`web/src/app/cursor-hide-filter.ts`, `terminal.ts`).
- **Switching sessions no longer leaves the previous session's output on
  screen.** A concurrent flush could invalidate the sequence number and
  swallow the callback that re-attaches the terminal container; completion
  callbacks are now queued and run once the in-flight write drains
  (`web/src/app/terminal.ts`).
- **Bringing a window back into focus no longer force-resizes the PTY.** A
  resize is sent only when the refit actually changed the column/row count,
  so two windows watching one session stop pushing their geometry at each
  other (`web/src/app/terminal.ts`).
- **Grok's full-screen views (`/resume`, `/history`, `/help`) no longer render
  as a blank screen** (`web/src/app/terminal.ts`).
- **The Grok conversation viewer no longer opens an empty transcript.** All
  candidate session directories are collected and the nearest one that
  actually contains messages wins, instead of the closest by timestamp — which
  could be an empty stub Grok had just created
  (`internal/hub/grok_history_handler.go`).
- Pressing Enter to confirm a Japanese IME conversion also submitted the
  free-text approval answer. The action-bar field and the mobile approval
  sheet now ignore Enter while a composition is active.
- **Arrow keys reach Claude's `/config` and `/model` menus again** even when
  the composer still contains text (`web/src/app.ts`).
- A `Q1`-style token inside a numbered option's label (for example
  "1. Remove the Q1 form") was treated as a new question heading, splitting
  one question into pseudo-sections and showing duplicate question tabs
  (`web/src/app/approval-parser.ts`).
- **Private paths were not redacted from bug reports when the development root
  was not on drive C:.** The redaction pattern hard-coded `c:`, so `kb`,
  `.ssh`, and `github\private` paths on any other drive were included
  verbatim. Drive letters are no longer part of the pattern, for both the
  private-path and home-directory rules (`internal/report/redact.go`).
- **On Windows, an exited process was reported as still running.** `pidAlive`
  treated "a handle could be opened" as alive, but Windows keeps the process
  object around after exit, so `many-ai-cli stop` waited out its timeout on an
  already-dead Hub and then force-killed a PID that may have been recycled to
  an unrelated process. Liveness is now decided by `GetExitCodeProcess`
  (`internal/hub/pid_windows.go`, `internal/launcher/pid_windows.go`).
- Only the first completion summary was published when a provider emitted
  several completion markers in one burst of output
  (`internal/hub/approval_native.go`).
- Clean-text transcript generation stopped at the first JSONL line larger than
  8 MiB and dropped every later event (`internal/sessionlog/transcript.go`).
- Spawning two worktree-backed sessions with the same label in the same minute
  could fail with a `git worktree add` error because both picked the same
  directory name; worktree creation is now serialized
  (`internal/hub/normal_worktree.go`).
- The LM Studio model list was cached without regard to the URL it came from,
  so changing `lm_studio.base_url` kept returning the previous server's models
  for up to a minute (`internal/hub/models_fetch.go`).
- Linux desktop shortcuts created by `many-ai-cli setup` now escape `%` in the
  executable path (`internal/setupcmd/setup_linux.go`).
- Leftover `launcher-active-*.json.tmp` files from a launcher killed mid-write
  are removed once they are older than an hour instead of accumulating
  (`internal/launcher/active.go`).
- **The web terminal no longer freezes on a stale frame after the wrapper
  reconnects to the Hub.** When a burst of PTY output overflows the wrapper's
  send queue, the wrapper deliberately drops the WebSocket and reattaches two
  seconds later — a designed self-recovery path. Its replay buffer was applied
  to the Hub's internal mirror only, so an already-open browser never received
  the bytes emitted during the gap. Terminals assume a lossless byte stream, so
  a TUI that repaints with absolute cursor addressing (Codex, Grok) drew every
  later frame at the wrong coordinates and could not catch up. The wrapper now
  reports how many PTY bytes it has read, the Hub tracks how many it has
  received, and on reattach exactly the missing tail is broadcast to connected
  UIs — no gap, and no duplicate of what was already displayed. Reattach also
  keeps the existing scrollback and VT mirror instead of truncating them to the
  64 KB replay window, so reloading the browser after a reconnect no longer
  loses history. Reattaches are now logged with `reattach replay gap`
  (`internal/hub/reattach_replay.go`, `internal/hub/wrapper_loop.go`,
  `internal/wrapper/wrapper.go`).
- **Text sent from the web UI is no longer swallowed when the wrapper
  reconnects.** In Codex sessions a message could stay sitting in the CLI's
  input box until Enter was pressed a second time. Two layers were at fault:
  the wrapper's 64-chunk PTY output queue overflowed on Codex's output bursts
  (measured at up to 582 chunks in a 100 ms window, 147 self-disconnects over
  13 hours, against a maximum of 30 chunks and zero disconnects for Claude),
  and the confirming CR that arrived during that window passed the Hub's
  "delivered" check and vanished, because the send path had no acknowledgement
  and a `nil` error did not mean arrival. The queue now holds 1024 chunks and
  coalesces pending output up to 256 KiB, and a new `pty_input_ack` message
  lets the Hub retain unacknowledged input and resend it on reattach. Resends
  keep their original sequence number so the wrapper's watermark can drop
  duplicates — an acknowledgement lost to the disconnect no longer results in
  the confirming CR being typed twice (`internal/hub/wrapper_loop.go`,
  `internal/wrapper/wrapper.go`, `internal/proto/messages.go`).
- **A wrapper that reconnects is no longer numbered as a new session.** When
  the wrapper dropped its own WebSocket after a queue overflow and reattached
  before the Hub had noticed the disconnect, the reattach loop read it as an ID
  collision with a different wrapper and allocated a new number — producing two
  cards for one process, an old one still showing a pending approval with
  nowhere to send the answer, and a new one starting from zero bytes with no
  scrollback (measured 2026-08-05: #15 and #17 both `pid=6224`). The PID the
  wrapper already sends on reattach is now matched together with provider and
  cwd; wrappers too old to send one still take the renumbering path, since the
  OS reuses PIDs and one alone is not proof of identity. Teardown of the
  superseded connection is also guarded, so a late-finishing old connection can
  no longer mark the live session disconnected, broadcast `session_end`, and
  discard its pending input and approval rules (`internal/hub/wrapper_loop.go`).
- **Answered Codex approvals no longer flicker back into the action bar.** In
  long, high-output sessions an already-answered approval block was re-detected
  as new on every reattach, TUI repaint and VT reflow, so the action bar
  rebuilt itself continuously and could not be clicked. Approval candidates now
  carry a logical identity and a replay boundary on the wire: the Hub batches
  detection while replaying and suppresses corrupted and reconnect-borne
  candidates, and the browser suppresses answered candidates by logical ID and
  generation. Action-bar DOM changes and PTY resizes are folded into a single
  settle so one candidate cannot drive a resize feedback loop. Approvals that
  are genuinely still waiting are shown as before
  (`internal/hub/approval_identity.go`, `internal/hub/approval_native.go`,
  `web/src/app/approval.ts`, `web/src/app/state.ts`).
- **The OpenCode approval bar no longer flickers and refuses clicks.** An
  approval's identity was derived from a snapshot of the whole terminal window,
  so a spinner frame or a ticking elapsed-seconds counter changed the signature
  and OpenCode re-broadcast `approval_detected` on every frame; the browser
  rebuilt the action bar each time. Identity is now scoped to the dialog itself
  (from `Permission required` down to the button row). Narrowing it exposed
  three follow-on problems that are fixed with it: hint-word detection and
  `/model` selector suppression still receive the full screen, the question line
  is extracted properly instead of always being empty (so two different requests
  are now distinguishable), and the button row is searched from the bottom up so
  a stale dialog left on screen is not picked up
  (`internal/hub/approval_native.go`).
- **OpenCode's second-stage approval now reaches the web UI.** Choosing "Allow
  always" makes OpenCode show a follow-up Confirm / Cancel dialog, which the
  Hub could not detect because its dialog detection keyed on a line containing
  "allow once" — wording the second stage does not have, along with "permission
  required". You had to switch to the terminal and press Enter there. The
  horizontal Confirm / Cancel button row is now recognised together with its
  "Always allow" heading, both stages are searched with the lower one on screen
  winning (the first stage often remains drawn above the second), and the
  approval bar's heading shows the permission pattern being granted so it is
  visible before the button is pressed (`internal/hub/approval_native.go`).
- **The "approval was withheld" banner no longer appears while the approval
  panel is on screen.** When only the Hub's VT mirror was corrupted, the browser
  could still rebuild the panel from its own xterm buffer, but that path never
  retracted the notice — so the panel and a message saying it had been withheld
  were shown at once. The banner's lifetime is now tied to whether the panel is
  actually displayed, which also makes it disappear when **↻ Re-detect**
  succeeds (`web/src/app/approval-ui.ts`).
- **Session cards can be reordered by drag and drop again, and new sessions
  appear in creation order.** Every render overwrote the drag-and-drop order
  with a provider-based sort, so a dropped card sprang back and the list was
  split up by AI agent; the drop handler itself had been working and was even
  saving successfully. Persistence was broken as well — the order is an array
  of numeric session IDs but was sanitised as an array of strings, so every
  element was discarded and nothing ever reached the server. The stored type is
  now `[]int`, with a lenient decoder that accepts both numbers and numeric
  strings so an older `config.yaml` does not fail to parse and trigger a
  `.bak` rescue plus a regenerated default config (`web/src/app/session-list.ts`,
  `internal/config/config.go`).
- **A terminal resize no longer produces a bogus `marker_leak` verdict.** The
  VT mirror's scrollback is discarded on resize, and the show/hide cycle of the
  suppression banner no longer amplifies into a `pty_resize` loop
  (`internal/hub/vt_buffer.go`, `internal/hub/input_gate.go`).
- **Tool results now appear in the Chat pane without a reload.** The parser's
  map of pending tool-call IDs was rebuilt empty on every parse call, so a
  result that arrived in a later incremental read had nothing to attach to and
  was dropped. Call/result association is kept across polls, messages carry a
  stable `message_id`, and reattach state is tracked separately with the
  generation verified, so a live tool result is rendered as it arrives
  (`internal/hub/agent_chat_parse.go`, `internal/hub/agent_chat_handler.go`).

### Removed
- **The temporary `/api/debug/batch-log` endpoint and its front-end
  instrumentation.** [0.5.1] introduced it to diagnose the batch-approval
  action bar and promised its removal once the cause was confirmed; the cause
  is fixed above, so the endpoint, the 25 `dlog` call sites, and the
  `~/.many-ai-cli/logs/debug/batch-log.jsonl` writes — which recorded approval
  answer bodies verbatim — are gone. Existing log files are left untouched
  (`internal/hub/debug_batch_log_handler.go`, `web/src/app/approval.ts`).
- **The temporary input tracing added while chasing the lost-keystroke bug
  above.** The wrapper wrote `wrapper-trace.jsonl` into the log directory —
  created with mode `0644`, appended to without rotation or a size cap, and
  active regardless of whether session logging was enabled — and the Hub logged
  a matching `input_trace` line carrying a hex tail of the same bytes. Because
  the traced bytes are whatever you type, that included passwords and API keys
  pasted into a session, unmasked, on every normal run. Both sides are removed:
  `internal/wrapper/trace.go`, `internal/hub/input_trace.go`, and their call
  sites. Existing trace files are left on disk — delete
  `~/.many-ai-cli/logs/wrapper-trace.jsonl` if one was produced by 0.5.x.
- **Two more pieces of temporary instrumentation that were still shipping.** The
  `/api/debug/ui-log` endpoint and its front end recorded every action-bar
  show/hide, every resize and its layout snapshot, and ran a 2-second timer that
  counted blank lines in the active terminal buffer — all enabled by default,
  writing a daily `logs/debug/ui-log-*.jsonl`. It was added to find what was
  driving the Codex resize oscillation, which is fixed above, and its own
  comment said to remove it once the cause was known. A second channel,
  `ui_input_trace`, reported every deferred-Enter decision to `hub.log` with no
  opt-in; it was added for the swallowed-keystroke bug, also fixed above. It
  survived the removal of the input tracing because it had no file of its own —
  it lived in three shared files. Both are gone
  (`internal/hub/debug_ui_log.go`, `web/src/app/debug-ui-log.ts`, and the
  `sendUITrace` / `traceEnter` paths).

### Security
- **Breaking: PIN sessions are now tracked on the server and bound to the
  device that logged in.** The PIN cookie carries a random nonce and a device
  hash — client IP, or the Tailscale identity when the Hub sits behind a
  loopback reverse proxy, combined with a coarse browser/OS bucket — next to
  the expiry, and the Hub only accepts a cookie whose nonce is still in its
  session registry. Cookies issued by earlier versions are rejected, the
  registry is in memory only so a Hub restart signs every remote client out,
  and moving to another network or browser requires entering the PIN again.
  At most 256 PIN sessions are kept and the oldest is evicted when a new login
  exceeds that (`internal/hub/pin_auth.go`).
- **Breaking: authentication cookies are now marked `Secure` when the request
  arrives over HTTPS.** This covers the Hub token cookie, the PIN cookie, and
  the deletion cookies sent on logout. TLS is detected either directly or, for
  loopback requests forwarded by a reverse proxy such as Tailscale Serve, from
  an `X-Forwarded-Proto: https` header. A proxy that reports `https` while the
  browser still talks plain HTTP will now have its cookies dropped by the
  browser (`internal/hub/http_helpers.go`, `pin_auth.go`, `auth_handlers.go`).
- **Breaking:** Explicit private-network `ollama.base_url` and
  `lm_studio.base_url` values now require `allow_private_hosts: true` in the
  corresponding config section. Only an omitted base URL keeps using the
  built-in loopback default without opt-in. Every explicitly configured
  private or loopback address—including `localhost`, `127.0.0.1`, `::1`, and
  loopback services on non-default ports—must opt in explicitly.
- **Breaking: model-list requests are now blocked at connect time** when they
  land on a private address without `allow_private_hosts: true`, which also
  catches host names that only resolve to a private IP at dial time. Redirects
  are capped at three hops and must stay on http/https without embedded
  credentials (`internal/hub/models_fetch.go`).
- **Breaking: WebSocket connections without an `Origin` header are rejected
  when the request is logically remote.** Origin-less connections are still
  accepted from local clients, which is what the wrapper uses
  (`internal/hub/server.go`).
- **Breaking: `MANY_AI_CLI_WHISPER_SERVER` is only honoured when it points at
  a whisper server binary name** (`whisper-server` / `server`, with or without
  the platform extension). Any other path is ignored and the Hub falls back to
  the managed binary (`internal/hub/whisper_manage.go`).
- **Logging out now invalidates the PIN session on the server.**
  `POST /api/auth/logout` revokes exactly the session presented by the
  request, so a copied cookie value can no longer be replayed until it
  expires, and revoke-all drops every PIN session in addition to rotating the
  token (`internal/hub/auth_handlers.go`).
- **PIN lockouts are no longer shared by every client behind a reverse
  proxy.** Requests that reach the Hub over loopback but are logically remote
  are bucketed per Tailscale identity instead of all landing in the proxy's
  `127.0.0.1` bucket (`internal/hub/pin_auth.go`).
- The Hub UI is now served with a Content-Security-Policy: scripts, styles and
  connections are restricted to same-origin (plus `ws:` / `wss:` for the
  WebSocket), plugins are blocked, `base-uri` is disabled and the page cannot
  be framed (`web/src/index.html`).
- Session-log redaction now masks xAI (`xai-…`), `gsk_…`, and Cohere / Mistral
  API keys, which in turn covers what bug reports and notification bodies can
  leak (`internal/sessionlog/sessionlog.go`).
- The custom notification sound stored in user preferences is now validated on
  save: only the Hub-managed `notify_sound_custom.bin` with an `audio/*` MIME
  type is kept (`internal/hub/user_prefs_handlers.go`).
- **The corrupt-approval-block dump now follows the session-log opt-in.** When a
  marker block arrives damaged, the Hub can save the rendered block together
  with the tail of the PTY bytes that produced it, so the mirror corruption can
  be reproduced later — the underlying cause is still unknown, so the diagnostic
  is worth keeping. It ran regardless of whether session logging was enabled,
  which is the same objection the pre-release audit raised against the input
  tracing: secrets are masked on the way in, but what is stored is still raw PTY
  output and masking can miss things. It is now off unless
  `log.session_enabled` is on (`internal/hub/approval_corrupt_dump.go`).
- **Temporary instrumentation is now tracked in a ledger and enforced by CI.**
  Three releases in a row shipped, or nearly shipped, debugging code that was
  meant to be temporary: the `/api/debug/batch-log` endpoint in 0.5.1, the input
  tracing in 0.5.x, and the two channels removed above. Writing "remove this
  once the cause is confirmed" in a comment did not work. `instrumentation.json`
  now records every piece of instrumentation with its purpose, its gate, the
  condition for removing it and a deadline, and `scripts/check-instrumentation.mjs`
  fails the build when instrumentation appears that is not in the ledger, when an
  active entry is always-on or past its deadline, or when an entry claims to be
  removed while the code is still there. It runs as its own Validate job and as
  part of the release preflight. It found the `ui_input_trace` leftover on its
  first run.
- **Transcript and workflow-journal reads are bounded before anything is
  allocated.** The new Chat pane and workflow progress read files the Hub does
  not control the size of. The message limit was applied only after the whole
  file had been parsed, and `ReadBytes` allocated an entire line before any cap
  was consulted, so one very long line was enough to exhaust CPU and memory;
  the workflow journal had no limit at all. Per-line length, cumulative bytes,
  record count and constructed message count are now capped up front, reads are
  paginated with a cursor, and a line over 4 MiB is carried across polls
  instead of being buffered whole. The tail page also commits its cursor at the
  same boundary as the records it actually returned, so hitting the 100 ms
  parse deadline part-way through a page can no longer skip the unparsed
  records permanently (`internal/hub/agent_chat_parse.go`,
  `internal/hub/workflow_journal.go`).

## [0.5.1] - 2026-07-22

### Added
- **Bug reporting from the Hub UI and the CLI.** A "🐞 Bug report" button in
  the Hub opens a dialog where you describe the symptom and the steps to
  reproduce; the Hub then opens a pre-filled GitHub Issue form. Everything
  that will leave your machine is shown in a preview first. The same flow is
  available as `many-ai-cli issue` (`--title` / `--provider` / `--dry-run`);
  under `MANY_AI_CLI_AUTO=1` only `--dry-run` is permitted. Environment
  details are gathered through an explicit allow-list (version, OS, arch, Go
  version, provider, model, User-Agent, hub port, per-provider last model) —
  the config file is never attached. Adds `POST /api/bug-report/preview` and
  `POST /api/bug-report/finalize`
  (`internal/hub/bug_report_handler.go`, `internal/report/`,
  `cmd/many-ai-cli/issue.go`, `web/src/app/bug-report-modal.ts`).
- **Optional session-log attachment for bug reports.** Off by default. When
  enabled, the last 200 lines are redacted and shown to you, and only after
  you confirm are they uploaded via `gh gist create --secret` and linked from
  the issue body. Without `gh`, or if the gist fails, or if the issue URL
  would exceed 8192 bytes, the redacted report is written to
  `~/.many-ai-cli/reports/` instead and GitHub opens with the title only.
- **Vietnamese language support.** Hub UI locale (`web/src/i18n/vi.json`),
  a `Tiếng Việt` entry in the language selector, automatic selection when
  `navigator.language` starts with `vi`, and `vi-VN` speech recognition.
  Vietnamese translations of the README, CLAUDE.md, and 11 manuals under
  `docs/` are included. The UI locale is at full parity with Japanese and
  English (1337 keys each).
  Contributed by [@ngav1491](https://github.com/ngav1491) in
  [#2](https://github.com/ishizakahiroshi/many-ai-cli/pull/2).
- **Copy button on each message in the Grok conversation viewer**
  (`web/src/app/grok-chat-viewer.ts`).
- **`include_body` toggle in Hub Settings.** The notification section now
  exposes the `notify.include_body` config key that was previously only
  editable by hand in `config.yaml`, with a note explaining that enabling it
  sends approval questions and completion summaries to an external service.
- **`hub.wrapper_send_write_timeout_sec` setting** (default 5) for the
  WebSocket write deadline used by the wrapper.

### Changed
- **Approval markers are now detected across scrollback.** The VT buffer keeps
  a 500-line scrollback ring and marker extraction scans 300 lines instead of
  the visible 120, so multi-question blocks taller than the terminal (as Grok
  emits) are picked up. Native approval detection still looks only at the
  current screen, to avoid re-detecting prompts that were already answered
  (`internal/hub/vt_buffer.go`, `approval_detector.go`, `wrapper_loop.go`).
- **The wrapper no longer blocks PTY reads on WebSocket writes.** Output now
  goes through a bounded 64-slot queue drained by a dedicated goroutine, so a
  stalled Hub connection can no longer freeze the wrapped CLI. If the queue
  overflows or a send fails, the connection is dropped as a transport fault
  rather than silently discarding output, and the existing 64 KB replay
  buffer restores a consistent screen on reconnect. The reconnect supervisor
  now distinguishes "Hub HTTP is alive but the WebSocket transport is broken"
  from a deliberate disconnect (`internal/wrapper/wrapper.go`).
- **AI-generated commit messages now follow Conventional Commits.** Subjects
  are `<type>(<scope>): …`, where the scope is the first non-generic segment
  of the deepest common directory (`src` / `internal` / `cmd` / `pkg` / `lib`
  are skipped, so `web/src/app` yields `app`). The verb is chosen from ten
  candidates including new `move`, `simplify`, and `handle` detections
  (`internal/hub/git_commit.go`).
- **The session list no longer reorders cards when approvals arrive.** Cards
  keep their position; pending approvals are indicated by the badge and the
  per-project pending count instead. Summary counts are localized and collapse
  to numbers only when space is tight (`web/src/app/session-list.ts`).
- **Working-directory favorites in the spawn panel are sorted automatically**
  by folder name (ties broken by full path) instead of being manually
  ordered, and every row now commits on mousedown
  (`web/src/app/spawn-panel.ts`).
- **Task-completion notifications no longer send the summary body by default.**
  `SendDone` now follows the same opt-in rule as approval notifications: only
  `session #<id>: <status label>` is sent unless `notify.include_body` is
  enabled, and when it is, the summary goes through `MaskSecrets` first.
  Previously the raw summary was sent to ntfy / webhook with truncation only.

### Fixed
- The ✕ on the action bar now suppresses the approval the same way the
  "✕ approve" control next to the input does. Previously it only hid the bar
  for 60 seconds, so the same question reappeared once the timer expired.
- The action bar could stay hidden after switching back to a session when the
  Hub had already delivered that marker. It is now redrawn whenever the bar is
  empty or not visible (`web/src/app/approval.ts`).
- A free-input option ("N. User specifies") was dropped when a single-section
  `Q1`-style block was flattened, so no free-input control appeared on the
  action bar (`web/src/app/approval-parser.ts`).
- PTY resize suppression while the approval bar is shown was cut from 60
  seconds to 350 ms, followed by one authoritative viewport-size update. This
  stops Codex from redrawing against a stale row count and fossilizing blank
  lines into the scrollback (`web/src/app/terminal.ts`).
- The preamble panel could not be expanded after being drag-resized, because
  the inline `max-height` survived; wheel events inside it no longer propagate
  to the terminal.
- Approval summary cards no longer stretch vertically and leave a large gap in
  column layouts (`web/src/styles/approval.css`).
- Dragging to select text in the Grok conversation and history viewers no
  longer clears the selection through focus recovery
  (`web/src/app.ts`, `web/src/app/attachments.ts`).
- **Session-dismiss no longer reorders other project groups.** Dismissing a
  session in one project group used to bump neighbouring groups up/down
  because their keys were not yet registered in `groupOrder`. Unknown keys
  are now auto-appended so the visible ordering is stable across dismiss /
  spawn cycles (`web/src/app/session-list.ts`).
- **Auto-dismiss after Claude Code exits is now 24 h, not 5 s.** The
  previous 5-second timer removed sessions from the list while the user
  was away from the desk, hiding recent exit context. Long-running desks
  now keep the finished session visible for up to a day.
- **Codex synchronized-update sequences pass through to xterm.js 6.0.0.**
  `ESC[?2026h` / `ESC[?2026l` were being stripped, causing Codex to
  redraw past output line-by-line on every turn. The sequence is now
  forwarded so xterm.js batches the repaint as intended.
- **`/api/debug/batch-log` diagnostic endpoint.** Temporary read-only
  endpoint for investigating the batch-approval action-bar redraw path;
  it will be removed once the underlying issue is confirmed fixed.

### Removed
- Drag-and-drop reordering of working-directory favorites in the spawn panel,
  superseded by automatic sorting (see Changed).

### Security
- **All bug-report output is redacted at every boundary** — preview, finalize,
  issue URL, and local fallback all pass through `internal/report/redact.go`.
  It masks provider and platform tokens (`sk-` / `sk-ant-api*`, `ghp_` and the
  other GitHub prefixes, `glpat-`, `xox[abprs]-`, `AIza`, `hf_`, `npm_`,
  `pypi-`, `xai-`, `gsk_`, AWS key ids, JWTs, PEM private key blocks),
  generic secrets (`?token=` / `Bearer` / `key: value` pairs / credentials in
  URLs), private paths, home directories (so the account name never leaks),
  non-loopback IP addresses, email addresses, and private hostnames.
- Attaching a session log requires a single-use preview token (32 random
  bytes, 15-minute TTL, constant-time comparison), so a gist is only created
  for content that was actually shown to you. Log reads are restricted to
  `.jsonl` files under `<log_dir>/sessions` after symlink resolution, capped
  at 512 KB, and returned gist URLs are strictly validated.
- **Second-pass audit fixes from `plan_bughunt_audit_2026-07-19.md`
  (F1 / F3 / F9 / F10 / F14 / F15 / F18 / F35).**
  - **F1**: `internal/hub/doctor_handler.go` now threads `r.Context()`
    through the diagnostics HTTP calls instead of `context.Background()`,
    so a cancelled client no longer leaks probe goroutines.
  - **F3**: `internal/hub/grok_history_handler.go` returns early when
    `os.UserHomeDir` fails instead of walking an empty root, which used
    to expand into the process CWD on some Windows setups.
  - **F9**: `internal/usagerelay` validates that the injected `hubURL`
    resolves to a loopback address before forwarding, closing an SSRF
    surface exposed to co-tenant processes.
  - **F10**: HTML escaping for approval / bug-report previews is now
    served by a single local `escapeHtml` helper that also escapes
    single quotes, replacing three drifting per-file copies.
  - **F14**: `privateNetworkBlockingDialContext` now resolves the
    hostname itself and dials the verified IP directly, eliminating a
    DNS-rebinding TOCTOU window between the allow-list check and the
    real dial.
  - **F15**: `handleNotifyConfig` now routes the incoming payload
    through `validateNotifyBackend`, so an invalid backend combination
    can no longer be persisted to `config.yaml` and crash on next load.
  - **F18**: `handleAuthLogin` performs a strict PIN pre-format check
    before hitting the crypto compare path, rejecting malformed input
    without touching timing-sensitive code.
  - **F35**: WSL "open dir" now spawns `explorer.exe <path>` directly
    instead of `cmd.exe /c start "" <path>`, closing a
    command-injection surface on paths containing `&` / `|` / `"`.
- Updated `golang.org/x/crypto` 0.52.0 → 0.54.0, `golang.org/x/net` 0.55.0 →
  0.57.0, `golang.org/x/sys` 0.45.0 → 0.47.0, `golang.org/x/term` 0.43.0 →
  0.45.0, and `modernc.org/sqlite` 1.51.0 → 1.54.0. Note that GO-2026-5932
  (x/crypto) has no fixed release upstream yet; `govulncheck` reports it at
  module level only and the affected symbols are not called by this project.

## [0.5.0] - 2026-07-13

### Added
- **`many-ai-cli setup` subcommand.** A one-shot post-install command for all
  three OSes (Windows / macOS / Linux). Creates a "Many AI Hub Start"
  shortcut on the desktop that launches `many-ai-cli serve` and opens the Hub
  in the browser. Introduced so non-technical users can go from `pnpm add -g`
  to a running Hub without touching a terminal.
- **`many-ai-cli doctor` subcommand.** Environment diagnostics that check
  provider CLIs (claude / codex / copilot / cursor-agent / grok / opencode),
  Hub port / token / ACL, Ollama and Whisper endpoints, Tailscale status,
  session log directory, and config.yaml validity. Available both as a CLI
  and via `/api/doctor` (`internal/doctor/doctor.go` +
  `internal/hub/doctor_handler.go`).
- **Auto-approval policy engine.** `~/.many-ai-cli/config.yaml` now supports
  an `autoapproval.*` section that lets you allow-list specific approval
  prompts by command / working-directory pattern, with hard-block guards
  against catastrophic patterns (`.*`, empty command). Implemented in
  `internal/autoapproval/policy.go` + `internal/hub/auto_approval.go`, with
  a simulation endpoint so you can preview what history would have been
  auto-approved.
- **`/api/git-diff` endpoint + Turn Diff viewer.** The Hub can now surface
  the working-tree git diff (tracked + untracked, with size cap and binary
  detection) for the session's cwd, so the browser Chat pane can show what
  a turn actually changed. Backed by `internal/hub/git_diff.go`.
- **`/api/grok-history` endpoint.** Reads Grok Build CLI's local session
  history (`~/.grok/`) and surfaces it in the Hub's Grok chat viewer,
  including UUIDv7 correlation and cwd matching
  (`internal/hub/grok_history_handler.go`).
- **`/api/input-config` + session activity / meta / store endpoints.** Fine-
  grained per-session metadata (labels, pin, color, note, tags, summary,
  auto-title) and activity heartbeats are now first-class API resources
  (`internal/hub/session_activity.go` / `session_meta.go` /
  `session_store_handlers.go` / `settings_handlers.go`).
- **Approval action + batch API rework.** `/api/approval/action` and
  `/api/approval/batch` are consolidated so the Hub UI can approve /
  reject / auto-rule single or multiple pending approvals in one round
  trip, with low-risk gating for `auto_rule` and deny-session support
  (`internal/hub/approval_action.go` + `approval_batch.go`).
- **Approval AI summary.** `[MANY-AI-CLI]` approval blocks now carry a
  short human-readable summary so the action bar / mobile sheet can show
  "what am I approving" at a glance (`internal/approval/summary.go`).
- **`[MANY-AI-CLI-DONE]` marker + done-summary panel.** Sessions now emit
  a completion marker with a 1-2 sentence recap that the Hub captures and
  persists per session (`internal/hub/done_summary.go`).
- **Normal-worktree mode.** Non-orchestration sessions can now opt in to
  running in a dedicated git worktree under
  `<repo>/.git-worktrees/<label>-<timestamp>`, on a branch named `many-ai/…`,
  so parallel work on the same repo does not step on each other's branches
  (`internal/hub/normal_worktree.go`).
- **Commit-all rework: AI commit message + push.** The Hub's "Commit all"
  path can now generate an AI commit message from the staged diff and
  optionally push in the same round (`internal/hub/git_commit_ai.go` +
  `push.go`).
- **First-run tour.** New users are walked through the Hub's core panels
  (session list, spawn, terminals, approvals, mobile connect) on first
  load (`web/src/app/first-run-tour.ts` + `styles/first-run-tour.css`).
- **Review UI + prompt templates + session-search palette + zero-session
  empty state.** The desktop Hub gains a dedicated review view for turn
  history, a CRUD palette for reusable prompt templates, a global
  session-search palette, and a friendlier empty state when no sessions
  exist yet.
- **Launcher active-session file lock.** The unified launcher now uses a
  cross-process file lock on Windows and Unix so multiple Hub / UI
  instances no longer fight over PTY resize ownership
  (`internal/launcher/active_filelock_unix.go` +
  `active_filelock_windows.go`).
- **Regression test additions.** `dismiss_race_test.go`,
  `usage_hooks_test.go`, `approval_action_test.go`,
  `approval_batch_test.go`, `approval_detector_test.go`,
  `approval_handler_test.go`, `done_summary_test.go`,
  `git_diff_test.go`, `grok_history_handler_test.go`,
  `normal_worktree_test.go`, `orchestration_test.go`,
  `session_activity_test.go`, `session_meta_test.go`, notify's
  `approval_actions_test.go`, plus wrapper `approval_rules_test.go`.

### Changed
- **Notify subsystem.** `internal/notify/notify.go` is restructured so
  each approval action can trigger its own event, with cleaner separation
  between ntfy / webhook / Web Push backends.
- **Orchestration.** `handleSpawnChild` and companion helpers gain
  timeout retries, child-log isolation, waitForInputReady staleguard, and
  richer board.md progress markers (`internal/hub/orchestration.go` +
  `internal/orchestrate/orchestrate.go`).
- **Session log / transcript pipeline.** Repetitive-progress-line
  filtering and transcript-line size handling are now shared between the
  live PTY stream, the persisted JSONL, and the exported `.txt`
  (`internal/sessionlog/*` + `internal/sessionstore/store.go`).
- **Config.** New settings (autoapproval, input-config, setup-related
  paths, external notification body toggle) are all backward-compatible
  additions to `~/.many-ai-cli/config.yaml`
  (`internal/config/config.go`).
- **Idle state / input gate.** State transitions are re-worked to
  suppress spurious idle detections that used to cause false-positive
  "session stuck" notifications.
- **UX improvements batch #11-#20.** A grab-bag of desktop and mobile
  UI refinements (app.ts / app-entry.ts / i18n / CSS) that ship together
  under this batch label.
- **README.ja synced.** The Japanese README gains the Light orchestration
  section that had existed only in the English README.
- **Spawn panel fav / history sort.** Favorites and history results in the
  spawn cwd picker are now sorted by manual order (favorites) and most
  recent first (history), instead of a single raw score.

### Fixed
- **Pre-release audit findings F1-F17** (see
  `docs/local/report_audit-v0.5.0_2026-07-13.md`).
  - **F1 / F3**: Bumped Go toolchain to 1.25.12 to clear
    `GO-2026-5856` (crypto/tls ECH privacy leak) and `GO-2026-4970`
    (os symlink + trailing slash root escape). `govulncheck ./...`
    now reports zero reachable findings (`go.mod`).
  - **F2**: `applyOneTapApproval` no longer leaves the pending map
    inconsistent when the PTY send fails; the pending entry is now
    restored so a retry is possible
    (`internal/hub/approval_action.go`).
  - **F4**: Orchestration board `## DONE` markers are validated
    against the emitting child's source file, closing an IDOR that
    let a sibling child forge another child's completion
    (`internal/hub/orchestration.go`).
  - **F5**: `ClearSessionHistory` now nulls the derived columns
    (`summary`, `auto_title`, `last_event_at`) so the session card
    does not keep displaying stale metadata after a clear
    (`internal/sessionstore/store.go`).
  - **F6**: Approval-rules injection uses an 8 MiB `bufio.Scanner`
    buffer so long AGENTS.md / CLAUDE.md files no longer fail
    silently at the 64 KiB default limit
    (`internal/wrapper/approval_rules.go`).
  - **F7**: ntfy / webhook approval and done-summary bodies are now
    opt-in via `notify.include_body` and pass through `MaskSecrets`
    when enabled (`internal/config/config.go`,
    `internal/notify/notify.go`, `internal/hub/push.go`).
  - **F8**: `internal/doctor` now checks the `http.NewRequestWithContext`
    error before use, eliminating a nil-panic path on malformed URLs
    (`internal/doctor/doctor.go`).
  - **F9**: Autoapproval `working_dir` regexes are compiled once at
    `Load` time and validated up front, instead of being recompiled
    on every evaluation (`internal/autoapproval/policy.go`).
  - **F10**: `autoapproval.AddRule` writes through a path-scoped
    mutex and a temp-file + rename atomic write, so concurrent rule
    edits can no longer corrupt `config.yaml`
    (`internal/autoapproval/policy.go`, `internal/securefile/atomic.go`).
  - **F11**: Added dedicated tests for `approval_batch.go`
    (`TestApprovalBatchAutoRuleRequiresLow`,
    `TestApprovalBatchDenySession`,
    `TestApprovalBatchApproveSkipsMidHigh`).
  - **F12**: Added `internal/doctor` test coverage
    (`TestOllamaHTTPChecks`, `TestWhisperHTTPChecks`,
    `TestTokenAndACLPermissions`).
  - **F13**: Consolidated duplicated code between `wrapperLoop` and
    `reattachLoop` in `internal/hub/wrapper_loop.go`.
  - **F14**: Split `handleSpawnChild` (cyclomatic > 15) into smaller
    helpers (`internal/hub/orchestration.go`).
  - **F15**: `pruneSessionRow` no longer races with in-flight
    `StoreEvent` calls; events for ended sessions are now skipped
    instead of resurrecting the row
    (`internal/sessionstore/store.go`).
  - **F16**: `/api/git-diff` now streams untracked files through
    `io.LimitReader` at the size cap, so a large untracked binary
    can no longer OOM the Hub (`internal/hub/git_diff.go`).
  - **F17**: `StartSession` picks a unique `virtual-live-<ts>` value
    for the `jsonl_path` column when the session has no on-disk
    log, avoiding a UNIQUE-constraint collision when multiple such
    sessions coexist (`internal/sessionstore/store.go`).

- Numerous mobile / desktop bugfixes documented individually in
  `docs/local/bugfix_*_2026-07-*.md` (session card tap-miss, codex
  SIGWINCH full-repaint scroll, OAuth login Ctrl+U prefix, Grok stop
  key ESC vs Ctrl+C, Claude Code TUI image attach regression, statusline
  settings skip, new-session startup latency 3x, disconnected-session
  dismiss ghost, single-line send CR absorbed, approval-only header
  button, done-summary history-panel removal, card message low-contrast
  color, star/pin unification, session card label gray / branch push-
  out, Grok approval options glued, orchestration tab icon mismatch).

## [0.4.0] - 2026-07-05

### Removed
- **Workbench tab and Hub-internal chat proxy retired.** The `Workbench` tab
  (SQLite-backed session history browser, timeline/summaries/redacted exports,
  prompt templates, task/policy notes, diagnostics, usage summaries,
  stale-session and worktree helpers) and the associated `/api/workbench/*`
  routes have been removed. The Hub-internal chat proxy that intercepted
  `ANTHROPIC_BASE_URL` / `OPENAI_BASE_URL` to capture request payloads
  (`internal/proxy/`, `internal/hub/chat_proxy*.go`) has also been removed;
  wrapped `claude` / `codex` sessions now talk directly to the upstream API.
- **Side effect: Sonnet 5+ default 1M context restored under the Hub.** Because
  Claude Code no longer sees a rewritten `ANTHROPIC_BASE_URL` pointing at an
  unknown gateway, it stops downgrading to the 200K cap and honours the
  Sonnet 5-era default 1M context window again. No more per-model
  `claude-sonnet-5[1m]` workaround. Ollama / LM Studio routing (which legitimately
  needs a rewritten base URL) is unaffected.
- Temporary `/api/debug/cursor-hide-log` diagnostic endpoint (introduced and
  removed within the v0.4.0 cycle).

### Added
- **Grok Build CLI provider support.** `many-ai-cli grok` (and `wrap grok`)
  now wraps xAI's official `grok` terminal coding agent in a PTY, joining
  Claude Code / Codex CLI / GitHub Copilot CLI / Cursor Agent CLI as the fifth
  supported provider. It is handled like Cursor Agent — `grok --model <id>`
  passthrough with no route or env injection, the shared approval-rules block
  injected into the project-root `AGENTS.md`, and official approval patterns
  from `resources/approval-patterns/grok.md`. `/api/spawn` validation,
  diagnostics, slash-command/approval-pattern sources, and the model picker
  were extended accordingly. Requires a SuperGrok or X Premium+ subscription;
  `many-ai-cli` never reads, stores, or proxies xAI session tokens.
- **opencode CLI wrapper.** `many-ai-cli opencode` (and `wrap opencode`) wraps
  the community `opencode` CLI in a PTY. Instead of pattern-scraping approval
  prompts, the Hub writes the provider's own `opencode.json` (`permission`
  field) into the session cwd: normal sessions get `ask` (surface the approval
  to the Hub UI), while orchestration child sessions get `allow` (bypass the
  provider's own approval so the conductor stays in charge). The original
  `opencode.json` is restored on session end.
- **Light orchestration API.** `POST /api/sessions/:id/spawn-child` lets a
  conductor session spawn child AI sessions with a role, provider, model,
  initial prompt, and optional cwd. The Hub creates
  `~/.many-ai-cli/orchestration/<orchestration_id>/board.md`, injects the
  board path into the child prompt, and watches the board for appended
  progress and `## DONE <role> session=<child_id>` markers. When the parent
  cwd is a git repository, children run in dedicated worktrees under
  `.many-ai-cli/worktrees/<orchestration_id>/<role>` by default. The Hub does
  not auto-merge child branches; the conductor / user decides what to merge.
  Also ships companion improvements: send-side duplicate guard, idle-false-
  positive suppression, board notification path isolation, and a
  `waitForInputReady` staleguard (`internal/wrapper/staleguard.go`).
- **VT-based approval marker detection.** In addition to the existing
  xterm.js buffer scan, the Hub now detects `[MANY-AI-CLI]` markers directly
  from the Hub-side VT stream (`internal/hub/approval_marker.go`). This
  catches approval prompts that the pure xterm scan used to lose to CUP
  positioning or the cursor-hide filter (a recurring class of v0.3.x bugs).
- **Configurable Ollama daemon base URL.** `ollama.base_url` in
  `~/.many-ai-cli/config.yaml` can now point Ollama routing at any HTTP(S)
  daemon reachable from the Hub process, not just `localhost:11434`. This
  supports host/guest setups such as Windows host + Hyper-V guest or Windows
  host + WSL guest: `/api/models` reads `<base_url>/api/tags`, Claude Code gets
  `ANTHROPIC_BASE_URL=<base_url>`, and Codex gets
  `OPENAI_BASE_URL=<base_url>/v1`.
- **Mobile UX overhaul.** A dedicated mobile home screen
  (`web/src/app/mobile-home.ts` + `web/src/styles/mobile-home.css`), a
  lightweight mobile terminal (`mobile-terminal-lite.ts`), and a mobile
  transcript view (`mobile-transcript.ts`) replace the previous
  responsive-only layout. The redesign covers the approval sheet, drawer,
  swipe-based navigation gestures, and PWA polish (manifest, icons, service
  worker updates).
- **Claude Code skill-derived slash-command auto-discovery.**
  `internal/hub/slash_cmd_fetch.go` (`discoverSkillSlashCmds`) walks
  `~/.claude/skills/*/SKILL.md` and surfaces registered skills in the Hub's
  slash-command listing.
- **Attachment filename sanitization.** `sanitizeFilename` in
  `internal/attach/store.go` keeps the original filename visible while
  stripping path-traversal and unsafe characters from the on-disk path.
- **Consolidated build info.** `internal/hub/buildinfo.go` centralizes the
  version / build metadata exposed by `/api/info` and the About panel, so the
  ldflags-injected values have a single source of truth on the server side.
- **Session log noise filter.** A repetitive-progress-line filter is applied
  when writing the clean transcript (`internal/sessionstore/store.go` +
  `noise_output_test.go`), so re-drawn progress bars no longer dominate the
  saved `.txt`.
- **Regression tests** for input splitting (`internal/wrapper/input_split_test.go`)
  and the cursor-hide filter (`web/src/app/cursor-hide-filter-fixtures.ts`).

### Changed
- README (English / Japanese) opening hook rewritten around "run multiple AI
  CLIs in parallel and approve from your phone" so the primary value
  proposition is clear from the first paragraph.
- Ollama routing env-var assembly now flows through
  `EnvPresetForWithOllamaBase`, deriving `ANTHROPIC_BASE_URL` /
  `OPENAI_BASE_URL` from `ollama.base_url` in one place.
- Windows resource metadata (`winres/winres.json` and the regenerated
  `rsrc_windows_*.syso`) is bumped to `0.4.0` so the executable properties
  dialog matches the release tag.
- The session-list / spawn-panel / settings / terminal / token-statusbar
  frontends were reorganized to share layout primitives with the new mobile
  UI without regressing the desktop Hub.

### Fixed
- Hotfix → develop merges no longer leave the develop-side version constant
  stale (`develop-version-stale-v0.3.4`).
- Cursor Agent no longer drops chunks of larger inputs that contain a Ctrl+U
  (`cursor-agent-ctrl-u-chunk-input-drop`).
- Grok history viewer no longer renders blank rows caused by leftover SGR
  state (`grok-history-viewer-sgr-blank`), and the Grok build display label
  no longer breaks alignment (`grok-build-display-label`).
- Grok responses and opencode pickers are no longer eaten by the cursor-hide
  filter (`grok-response-discarded-by-cursor-hide-filter`,
  `opencode-picker-discarded-by-cursor-hide-filter`).
- The orchestration conductor's initial prompt is now submitted with an
  Enter (`orchestration-conductor-initial-prompt-not-submitted`), and
  codex child sessions spawn reliably again
  (`orchestration-codex-child-spawn-failures`).
- Mobile drawer no longer shows a transparent background layer or lingers on
  PC-width viewports (`mobile-drawer-bg-layer-transparent`,
  `mobile-drawer-residue-on-pc-width`). The floating hamburger, header height,
  and tab bar dead space were also fixed
  (`mobile-header-band-floating-hamburger`, `mobile-header-height-reduction`,
  `mobile-header-tab-bar-dead-space`).
- Empty input bar no longer renders a stale placeholder height
  (`input-bar-empty-placeholder-height`), and clicks in the empty wrap area
  no longer lose focus (`input-wrap-empty-area-focus`).
- The Hub marker filter no longer swallows CUP positioning, so layouts
  driven by cursor positioning stay intact
  (`hub-marker-filter-strips-cup-positioning`).
- Batch approval Q-tabs no longer overflow the action bar
  (`batch-approval-tabs-overflow`), and marker blocks no longer collapse
  onto a single line (`marker-block-line-collapse`).
- The spawn cwd chip no longer collides with a full-path prefix
  (`spawn-cwd-chip-fullpath-prefix-collision`).
- Approval popups no longer leak across sessions
  (`approval-popup-cross-session-leak`).
- Local-LLM routing fixes for Qwen via LM Studio / Ollama
  (`local-llm-qwen-lmstudio-ollama-unusable`).
- **WebGL terminal renderer works again (vendored xterm.js generation mismatch).**
  The vendored `xterm-addon-webgl.min.js` had been updated to 0.19.0 (the
  xterm.js 6.0.0 generation, which requires the `mainDocument` API of the
  terminal core), while `xterm.min.js` and the fit / unicode11 / web-links
  addons were still the older 5.x-generation files — only the license ledger
  and the About dialog had been bumped to 6.0.0. Every `loadAddon` call then
  threw `Cannot read properties of undefined (reading 'createElement')` inside
  the addon, so the UI silently fell back to the DOM renderer on each session
  switch, re-introducing the fullwidth-glyph / selection-highlight drift the
  WebGL renderer exists to fix. The vendored core (`xterm.min.js`,
  `xterm.min.css`) and the three addons are now the actual 6.0.0-generation
  artifacts, matching the ledger.
- **Orchestration fallback ID no longer collides across Hub restarts.** When a
  conductor started a child via `spawn-child` without going through
  `/api/orchestration/create`, the orchestration ID was `s<parentSessionID>`
  (e.g. `s3`). After a Hub restart the session number was reassigned from #1,
  so the same conductor session ID could reuse the previous run's
  `~/.many-ai-cli/orchestration/s<N>/board.md` (header/purpose stayed from the
  old run) and its `child-<sessionID>.md` history. The fallback is now
  `s<parentSessionID>-<UnixNano>`, which is unique per Hub start. Existing
  `s<N>/` folders are harmless leftovers and can be moved aside or deleted
  manually.
- **No more scroll residue when switching between terminals.** `attachTerminal`
  used to append the terminal DOM node first and then flush the buffered
  chunks that had accumulated while the tab was hidden, which made the target
  tab briefly show the pre-switch viewport and then scroll down through the
  buffered output. `flushPending` now takes an `onDrained` callback, and
  `attachTerminal` flushes first — appending the container, releasing hidden
  WebGL renderers, scrolling to the bottom, and fitting the terminal only
  after the buffered chunks are fully written.

## [0.3.4] - 2026-06-22

### Fixed
- Replace real-data test fixtures and docs with synthetic equivalents
  (kb-derived names detected by the cross-repo secrets-scan sweep on
  2026-06-22). Parser validation coverage (long Japanese preamble, full-width
  punctuation, line-wrapped `(Y:1/N:0)` shape, 3-item `・`-separated list) is
  preserved.

## [0.3.3] - 2026-06-20

### Fixed
- **Spawn no longer overrides the CLI's default model.** When a session was
  spawned from the UI with the model field left on *auto*, the Hub re-injected
  the previous `last_model` as an explicit `--model` argument. This silently
  overrode the model the user had picked with the CLI's own `/model` command —
  in particular it clobbered the 1M-context Opus variant on Max plans and pinned
  the session back to a 200K window. The Hub now omits `--model` unless a model
  is explicitly selected, so the CLI's own default (including the auto-granted
  1M window) is respected. The spawn panel also stops pre-filling the model
  field from the saved value (`spawn-model-override`).

### Added
- 1M-context Opus variants (`claude-opus-4-8[1m]` / `claude-opus-4-7[1m]`) are
  now selectable in the spawn model list for users who want to pin them
  explicitly.

## [0.3.2] - 2026-06-16

### Added
- **Built-in API proxy + Payload chat view (β).** The Hub now embeds a
  transparent HTTP proxy for `https://api.anthropic.com/v1/messages`,
  `https://api.openai.com/v1/chat/completions`, and
  `https://api.openai.com/v1/responses`. Wrapped CLIs (Claude Code / Codex CLI)
  are pointed at the local proxy via `ANTHROPIC_BASE_URL` / `OPENAI_BASE_URL`
  env injection, so every request/response is captured per session without TLS
  MITM or CA distribution. A new "Payload 表示 (β)" toggle on the chat pane
  shows a clean, structured turn list sourced from the proxy (independent of
  PTY scraping), and each turn has a `[Raw]` toggle that opens the raw JSON.
  `Authorization` headers are stripped before the payload reaches the in-memory
  sink — credentials are never persisted.
- **Tailscale wizard: inline "Enable external exposure" button.** The mobile
  connect wizard step ④ now ships a one-click button that flips the Tailscale
  serve toggle from inside the wizard instead of bouncing the user back to the
  toolbar.
- README (English / Japanese) now flags the smartphone section as a
  beta / draft preview shipped in v0.3.x.

### Fixed
- **Approval popup garbage.** ANSI escape leftovers in the action-bar question
  panel (`approval-popup-stripansi-garbage`), the missing option 1 in
  wrapped-fallback layouts (`approval-fallback-wrapped-opt1-missing`), the free
  input misalignment in inline-right layouts (`approval-free-input-inline-right`),
  the Q-tab shrinkage when a batch preamble was long
  (`batch-preamble-shrinks-qtabs`), and the preamble's table/rule garbage are
  all addressed by moving the preamble inside the marker and stripping any
  rules/tables that slip through.
- **Token statusbar / cost popover.** The cost popover no longer ends up
  visually behind the statusbar (`token-statusbar-cost-popover-under-statusbar`).
- **Live status palette popover.** No longer clipped at the terminal edge
  (`live-status-palette-popover-clipped`).
- **Spawn cwd.** Typed paths are now existence-checked before the session is
  created (`spawn-cwd-existence-unchecked-for-typed-path`).
- **Session card order.** Eliminated the random-snapshot reorder that swapped
  card positions on refresh (`session-card-order-random-snapshot`).
- **Card branch badge.** Restored right padding on the branch badge
  (`card-branch-badge-right-padding-gap`).
- **AI commit message marker.** Stripped the stray bullet prefix that leaked
  into the generated commit message (`commit-ai-marker-bullet-prefix`).
- **Project group grid button style.** Aligned with the rest of the grid
  (`project-group-grid-btn-style`).
- **Quick-command settings.** Restored vertical breathing room
  (`quick-cmd-settings-vertical-compress`).
- **Settings confirm.** Confirmation now uses the toast pattern instead of
  closing the panel (`settings-confirm-closes-panel-toast-unify`).
- **Workflow modal.** Spinner now settles correctly
  (`workflow-modal-spinner-not-settling`); progress bar percentage is readable
  again (`workflow-progress-bar-pct-unreadable`).
- **Mobile statusbar overflow.** Long status text no longer pushes the
  statusbar off the viewport (`mobile-statusbar-overflow`).
- **Mobile WebSocket auth.** The mobile flow now falls back to the cookie when
  the URL token is unavailable (`mobile-ws-token-cookie-fallback`).

## [0.3.1] - 2026-06-14

### Fixed
- The approval action bar no longer renders a tall empty column to the left of
  the question panel. In the batch / single-question / multi-select layouts the
  `APPROVAL NEEDED` label kept `flex-basis: 100%` (intended for the wrapped row
  layout), which in the `flex-direction: column` variants behaves as a
  100%-height basis and pushed the question tabs/panel into a second wrapped
  column. The label now uses `flex-basis: auto` and the column layouts set
  `flex-wrap: nowrap`.

### Changed
- The Cursor Agent slash-command resource
  (`resources/slash-commands/cursor-agent.md`) is now populated from the
  official Cursor CLI documentation (about 22 commands such as `/plan`, `/ask`,
  `/model`, `/auto-run`, `/sandbox`, `/compress`) instead of the previous
  4-command placeholder.

## [0.3.0] - 2026-06-13

### Added
- **npm registry distribution.** `many-ai-cli` is now installable with
  `pnpm add -g many-ai-cli` (fallbacks: `bun install -g` / `npm install -g`).
  Each platform's native Go binary ships in an optional dependency package
  (`many-ai-cli-<os>-<arch>`), so no standalone exe is downloaded in a browser
  and no Mark-of-the-Web SmartScreen prompt is triggered. The release workflow
  stages the GoReleaser binaries into the npm packages and publishes them with
  provenance.
- Windows release archives now include `unblock-windows.cmd`, a local helper
  that runs PowerShell `Unblock-File` for `many-ai-cli*.exe` files after zip
  extraction.
- **Detached Session Grid.** AI and Shell sessions can be popped out into a
  separate browser window as a standalone grid (with presets such as
  "Claude + Shell 2x2" / "Shell 3x3"); the Hub keeps managing approvals and
  session state from the main window.
- **Shell sessions.** A plain interactive shell (PowerShell / bash / sh) can be
  spawned as a regular Hub session alongside AI sessions; AI-only features
  (approval injection, Chat, token bar) are disabled automatically for shell
  sessions.
- **Always-on status bar.** A single bottom line shows the active session's
  state, provider/model, work label, project/branch and changed-file count,
  context-window gauge, token counts, prompt-cache hit rate, per-session and
  daily cost, burn rate, elapsed time, connection state, and a fleet badge
  (toggleable in Settings). Token/cost segments are populated for Claude and
  Codex sessions.
- **Model picker with Ollama routing.** The spawn form can select Anthropic /
  OpenAI / Ollama Cloud / Ollama Local models; the Hub injects the matching
  `ANTHROPIC_*` / `OPENAI_*` environment variables per session, with no shell
  setup required.
- **Voice input.** Prompts can be dictated through Browser speech recognition or
  a local Whisper server, including a Windows x64 managed whisper.cpp installer
  and an iPhone-Safari → Hub → PC Whisper relay, with near-silence and
  hallucination-phrase filtering on the Hub side.
- **Mobile / smartphone access.** The Hub UI is responsive (single-column layout
  on narrow viewports, touch-sized controls, and a mobile key panel for
  Esc/Ctrl/arrows) and documents reaching it from a phone over an SSH local
  forward; no public exposure is required or supported.
- **Outbound approval notifications (ntfy / webhook).** In addition to Web Push,
  the Hub can POST approval notifications to an ntfy topic or a generic webhook,
  which still works when no browser tunnel is connected. The Hub token is never
  included in the payload.
- **Token-less loopback access.** Requests from a `127.0.0.1` origin can reach
  the Hub UI without the URL token, configurable via an allowed-hosts setting;
  remote and tunnelled access still require the token.
- **`uninstall` subcommand.** `many-ai-cli uninstall [--purge]` removes settings
  and logs, and with `--purge` also removes the binary itself.
- **Unified launcher with connection profiles (cross-platform).**
  `many-ai-cli-launcher` handles WSL, SSH `serve`, and SSH `tunnel` profiles
  from one profile file and can reconnect to resident remote Hubs without
  restarting the remote session. The launcher binary now ships for Windows,
  Linux, and macOS (in every release archive and in the deb/rpm/Homebrew
  packages): SSH `serve`/`tunnel` profiles work on all three, while `wsl`
  profiles remain Windows-only and report a clear error elsewhere.
- **Workbench tab and session history.** The Hub now keeps a SQLite-backed
  session store and exposes stored sessions, timeline events, summaries,
  redacted exports, prompt templates, task/policy notes, diagnostics, usage
  summaries, stale-session views, file context helpers, and worktree helpers.
- **PWA and opt-in Web Push notifications.** The web UI ships a manifest,
  icons, service worker, push subscription settings, local VAPID key storage,
  and approval notifications that omit the Hub URL token.
- **Remote server / Docker deployment assets.** GHCR image publication, loopback-only
  per-user compose samples, resource limits, health checks, and an idempotent
  `aac-update.sh` workflow support resident remote Hub operation.
- **Files and Git operations.** The Files tab can create folders, save text
  files with base-mtime conflict detection, and delete empty folders. The Git
  view can fetch refs, run `git pull --ff-only`, and run a guarded plain
  `git push` (force/tag/delete disabled, non-interactive, confirmation dialog
  showing branch name and ahead count) from guarded Hub endpoints.
- **Additional provider coverage.** GitHub Copilot CLI and Cursor Agent CLI
  approval patterns, slash-command resources, usage links, and instruction
  injection paths are documented and wired into the Hub UI.

### Changed
- **Renamed the project from `any-ai-cli` to `many-ai-cli`** (binary, config
  directory `~/.many-ai-cli/`, `MANY_AI_CLI*` environment variables, approval
  markers `[MANY-AI-CLI]`, Hub banner, and all public docs/UI strings). The npm
  package name `any-ai-cli` was too similar to an existing package, so the
  project is published as `many-ai-cli`.
- README and release-operation docs now distinguish Mark-of-the-Web,
  SmartScreen, Smart App Control, organization policy, and checksum/signature
  verification for unsigned Windows builds, prefer package-manager installation
  when available, and keep the GitHub Releases zip as the manual fallback.
- The public README files now describe v0.3.0 features, platform validation,
  Docker deployment, PWA/Web Push behavior, and Go 1.25 build requirements.
- The Release workflow now lets GoReleaser's before-hooks perform the frontend
  install/build once, avoiding a duplicate `npm ci` + `npm run build` step.
- Windows resource metadata is bumped to `0.3.0` so executable properties and
  manifests match the release tag.
- Browser-side third-party notices now match the xterm 6.0.0 package versions
  used by the current frontend type/dependency set.

### Fixed
- Switching between sessions stays responsive after long-running connections:
  per-session pending output is now capped so a backlog no longer makes the
  first paint after a tab switch sluggish.
- Terminal output is no longer duplicated when the PTY size and the xterm.js
  render size briefly disagree during a window resize.
- Numerous terminal, approval, and voice UI refinements across xterm rendering,
  action-bar positioning/clearing, multi-pane interactions, Codex/Claude prompt
  detection, and voice diagnostics.
- GoReleaser no longer creates a Windows arm64 archive containing only
  the launcher binary and no matching main binary; Windows release
  archives remain x64-only until both binaries support arm64 together.
- SSH tunnel profile URLs now URL-encode Hub tokens for `/api/info`,
  `/api/net-hint`, and the browser URL, so manually configured tokens cannot
  break query parsing.
- The Hub status/probe URLs now also URL-encode tokens before local HTTP
  requests.
- Terminal output filtering now handles synchronized update control sequences
  without batching repaint output until the next user input.
- Public Docker samples no longer contain a personal user/service name.

### Removed
- **`any-ai-cli-wsl.exe` (standalone WSL launcher).** The unified Windows
  launcher `any-ai-cli-launcher.exe` fully replaces it: a `wsl` profile
  provides the same behavior (`bash -ilc` startup, `ANY_AI_CLI_WSL_LAUNCHER=1`,
  automatic port selection, browser open, and WSL-side orphan cleanup). The
  Windows release zip now ships `any-ai-cli.exe` and `any-ai-cli-launcher.exe`.

## [0.2.2] - 2026-05-24

### Changed
- Release archive names are now easier to read for end users: `windows-x64`,
  `linux-x64`, `macos-intel`, and `macos-apple-silicon` replace the previous
  `windows-amd64` / `linux-amd64` / `darwin-amd64` / `darwin-arm64` names.
  README download tables and WSL install instructions were updated to match.
- Windows executable file properties (`FileVersion` / `ProductVersion`) now
  report the release version instead of the stale `0.2.0` value.

## [0.2.0] - 2026-05-24

### Added
- **Files tab.** Project groups now open a persistent Files tab with a
  2-pane file tree and Markdown/code preview. Text preview uses vendored
  `marked.js`, `DOMPurify`, and highlight.js, with context actions for opening,
  copying paths, moving files, and renaming files. Existing tabs are restored
  per project after Hub restart.
- **Read-only Git view.** Clicking a session card's branch badge opens a Git
  tab with commit history, commit details, changed files, truncated diffs, ref
  switching (local / remote / tag / `--all`), row context-copy actions, and
  tab restore.
- **Commit all from the Hub.** The Git tab can stage all working-tree changes
  with `git add -A` and create a local commit after a Review step. The modal
  supports subject/body editing and commit-message generation. Push is never
  run by this action.
- **Chat history, split view, and multi-pane monitoring.** The unified tab bar
  now includes Terminal / Chat / Split / Multi / Files / Git. Chat history is
  built from the live PTY stream, Split keeps it beside the terminal, and Multi
  can show several sessions in a grid.
- **Multi-question approval action bar.** A single `[ANY-AI-CLI]` approval block
  can contain multiple numbered questions. The Hub renders them as stacked
  choices with progress, clear, keyboard navigation, and "Submit all"; selected
  answers are sent back to the PTY as a space-separated digit string.
- **Approval pattern profiles with remote sync.** Approval trigger phrases are
  fetched from `resources/approval-patterns/{claude,codex,common}.md` on
  GitHub at Hub startup (24h TTL). Each provider now has an `official`
  read-only profile and a user-editable `custom` profile, with Settings UI to
  switch profiles and copy official patterns into custom.
- **Server-side user preferences.** Voice, notification sound, avatar,
  approval auto-switch, quick commands, usage links, favorites, session order,
  and spawn defaults are stored under `user_prefs:` in
  `~/.any-ai-cli/config.yaml` via `GET/PUT /api/user-prefs`, so they survive
  port changes and WSL launcher use.
- **User avatar customization.** The chat view can show a configured user icon
  or display-name initial, stored through server-side user preferences.
- **WSL launcher.** A new Windows-only `any-ai-cli-wsl.exe` starts
  `any-ai-cli serve` inside WSL, chooses a Windows-side-safe port when needed,
  opens the Windows browser, sets `ANY_AI_CLI_WSL_LAUNCHER=1`, and cleans up
  WSL-side orphan `serve` processes on launcher exit.
- **Clean transcript command.** `any-ai-cli log-clean <session.jsonl>
  [-o transcript.txt]` generates the same ANSI/control-code-stripped transcript
  format that the Hub writes automatically on session end.

### Changed
- **Release artifacts now match the documented install flow.** The Windows
  GoReleaser zip now includes both `any-ai-cli.exe` and the WSL launcher
  `any-ai-cli-wsl.exe`; README install instructions now refer to the actual
  zip artifacts rather than standalone executable names.
- **Internal docs browser names were renamed to Files.** Public API paths moved
  from `/api/docs-*` to `/api/files-*`, with one-shot browser storage migration
  from old docs keys to files keys.
- **Hub auto-spawn now opens a dedicated console window on Windows.** When a
  wrap command (`any-ai-cli claude` / `codex` / `wrap <provider>`) auto-starts
  the Hub via `ensureHub`, the spawned `any-ai-cli serve` process is now
  created with `CREATE_NEW_CONSOLE`, so the ANY-AI logo banner and the
  "WARNING: This window is connected to the Web UI. Do not close it." line
  appear in a visible terminal window titled `any-ai-cli [hub]`. Previously
  the child inherited the parent's console and the banner was overwritten
  by the wrapper's PTY output, leaving the Hub effectively invisible. Unix
  behavior is unchanged: stdout/stderr stay inherited from the parent
  terminal.
- **Startup banner warning is now English-only and uses reverse video.** The
  Japanese warning "注意: この画面は Web UI と連結しています。閉じないでください。"
  was replaced with the English equivalent. The blink ANSI code (`\x1b[5m`)
  was dropped because Windows Terminal / ConPTY / VS Code integrated
  terminals ignore it; the warning now uses Bold + Reverse Video + Bright
  Orange so it stands out as an orange highlight bar on any terminal.
- Terminal auto-follow and wheel scrolling were simplified around the
  xterm.js bottom state, reducing snap-back after submit, approval resolution,
  and session switches.
- UI terminology, i18n keys, localStorage keys, and CSS classes now consistently
  use "files" rather than "docs" for the project file browser.
- Documented the Windows distribution limitation: release binaries are not
  Authenticode-signed yet, so Windows 11 Smart App Control may block
  `any-ai-cli.exe` on PCs where that protection is enabled.

### Fixed
- Release metadata was aligned for v0.2.0: Windows resource JSON and regenerated
  `.syso` files now report `0.2.0` / `0.2.0.0` instead of the stale v0.1.3
  values in the Windows Properties dialog.
- Files tab Markdown preview links render again with the vendored marked v12
  renderer signature. Relative Markdown/text links now keep their visible text
  and are routed through the Files preview link handlers.
- Release-build console noise was removed from the Web UI by dropping the
  leftover app build marker and voice-input `[VOICE-DBG]` logs while keeping
  the in-app voice diagnostic event history.
- Browser-side third-party license notices now include the current highlight.js
  copyright line from the vendored header.
- Release guidance no longer points at the missing `docs/any-ai-cli-design-v0.1.0.md`
  file; agent and release docs now use `docs/v0.2.0-any-ai-cli-design.md` as the
  current design source of truth.
- Codex and Claude approval detection now catches additional native prompt
  shapes, including free-form numbered choices and Codex approval prompts that
  appear while the terminal is not already scrolled to the bottom.
- Approval bars clear more reliably after direct terminal input, session
  switching, `/clear`, and action submission.
- File preview scrolling, empty tree messages, search filtering of child nodes,
  parent-git-root selection, restored orphan tabs, and cross-filesystem
  relative-path copy behavior were corrected.
- Windows GUI-spawned Claude/Codex sessions no longer disconnect immediately
  when inherited PATH entries are stale, empty, or contain `%VAR%`-style user
  path segments such as `%PNPM_HOME%\bin`.
- WSL integration fixes include folder picking through Windows dialogs,
  opening WSL files/directories with Windows handlers, defaulting launcher logs
  to the Windows user profile when launched from `any-ai-cli-wsl.exe`, and
  correct banner/logo rendering with East Asian width and console mode handling.
- Voice input fixes include avoiding competing microphone captures, normalizing
  trigger phrases, adding a diagnostic panel, and surfacing save-error details
  for user preferences. Wake-word code remains hidden/disabled in v0.2.0.
- Reverse-video terminal output no longer becomes unreadable white blocks in
  the Hub terminal theme.

## [0.1.3] - 2026-05-11

### Fixed
- Codex approval prompts that follow the repository-standard plain
  `(Y:1/N:0)` format are now detected even when they are not wrapped in
  `[ANY-AI-CLI]` markers, so the Hub action bar appears for those
  confirmations.
- The favicon approval badge redraws after the base icon finishes loading,
  preventing missed pending-count indicators during initial page load.
- Voice input no longer opens a second live microphone stream just to animate
  the waveform, avoiding conflicts with the browser Speech Recognition
  microphone capture.

### Changed
- Local `dev` builds now derive the displayed version from the nearest Git tag
  when run from the repository, while release builds still use the GoReleaser
  `main.version` ldflags value as the source of truth.

## [0.1.2] - 2026-05-11

### Added
- **Single source of truth for the version string.** `cmd/any-ai-cli/main.go`
  declares `var version = "dev"`, populated at release-build time by GoReleaser
  via `-X main.version={{.Version}}`. The Hub server returns it from
  `/api/info`, and the Web UI fetches it on load to render in the settings
  panel and the About panel. See `docs/manual_release.md` for the full design
  and the items still bumped manually (winres metadata, README references).
- `.gitattributes` pinning `THIRD_PARTY_NOTICES.md` and
  `web/src/vendor/THIRD_PARTY_LICENSES.txt` to LF, so the third-party check
  is byte-stable across `core.autocrlf` settings on Windows runners.

### Fixed
- Hub marker filter emits `\x1b[J` (erase-display-below) after a
  `[/ANY-AI-CLI]` end marker, so prompt remnants below the action-bar marker
  are cleared instead of leaving stale glyphs behind.
- `TestBaseName` is OS-neutral via `filepath.Join` instead of a hard-coded
  Windows path. Linux CI runners no longer fail because `\` is treated as a
  literal character there.
- `scripts/local/gen-third-party-notices.ps1` normalizes embedded LICENSE
  line endings to LF and writes the output via `WriteAllText` with explicit
  LF, eliminating the OS-dependent drift that previously flagged the file
  as outdated only on CI.

### Changed
- Hardcoded version strings removed from `web/src/index.html` and
  `web/src/i18n/{ja,en}.json`. The About-panel translation uses the i18n
  placeholder `{version}` and gets resolved at runtime.
- `.gitignore` ignores the entire `.claude/` directory (was only filtering
  `settings.json`), since `worktrees/` and `scheduled_tasks.lock` are also
  per-developer state.
- `winres/winres.json` and the regenerated `cmd/any-ai-cli/rsrc_windows_*.syso`
  reflect 0.1.2, so the Windows .exe Properties dialog matches the runtime
  version.

## [0.1.1] - 2026-05-11

Initial official public release. v0.1.0 was an experimental pre-release that
was never published; its commit history was rewritten away during v0.1.1
preparation, so v0.1.1 is the earliest version visible on GitHub.

### Added
- Hub server (`any-ai-cli serve`) with xterm.js Web UI:
  - Live PTY output streaming.
  - Action-bar approval detection from xterm.js buffer scans.
  - Approval response routed back to PTY; Hub UI dismisses the action-bar
    when approval is resolved by direct terminal input.
  - Image attach (paste / drag-and-drop → local save → PTY inject).
  - Slash-command capture for Claude Code (Ctrl+O folded sections).
  - Session spawn from `/api/spawn`.
  - Approval pattern editor and approval-rules opt-in.
- Wrapper subcommands `any-ai-cli claude` / `any-ai-cli codex` that
  auto-launch the Hub when not already running and connect to it.
- GoReleaser distribution for Windows / Linux / macOS (amd64) and
  macOS (arm64). Single Go binary per platform.
- `SHA256SUMS.txt` is signed with cosign keyless signing.
- Idle timeout, log rotation, slash-command fetch, settings panel.

### Notes
- Real-environment verification: Windows. Linux/macOS builds are produced
  but not deeply validated.
- Gemini CLI is intentionally out of scope for wrapping; see
  `docs/v0.2.0-any-ai-cli-design.md` for the rationale.

[Unreleased]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.14.0...HEAD
[0.14.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.12.1...v0.13.0
[0.12.1]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.11.1...v0.12.1
[0.11.1]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.10.0...v0.11.1
[0.10.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.9.0...v0.10.0
[0.10.0-rc.2]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.9.0...v0.10.0-rc.2
[0.9.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.3.4...v0.4.0
[0.3.4]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.2.2...v0.3.0
[0.2.2]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.2.0...v0.2.2
[0.2.0]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.1.3
[0.1.2]: https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.1.2
[0.1.1]: https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.1.1
