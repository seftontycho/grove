<div align="center">

# grove

**Instant worktrees. Instant sessions. Zero friction.**

grove pairs git worktrees with your terminal multiplexer ([zellij](https://zellij.dev), [tmux](https://github.com/tmux/tmux), or [Rex](https://www.superlogical.com/)) so you can switch between any repo and branch — each with its own isolated workspace, editor, and shell.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)

[Getting Started](#getting-started) •
[Installation](#installation) •
[Configuration](#configuration) •
[Commands](#commands) •
[Documentation](https://seftontycho.github.io/grove)

</div>

---

## What is grove?

Context switching is expensive. Stashing changes, checking out branches, killing your editor, relaunching — it all adds up. grove eliminates this entirely.

With grove, every repo+branch combination gets a **dedicated git worktree** (so your working trees never interfere) and a **dedicated multiplexer session** (so your terminal layout is always ready). Jump between `frontend/main`, `api/feat/auth`, and `infra/hotfix` as fast as you can type — no stashing, no losing your place.

grove works with **zellij**, **tmux**, and **Rex**, and auto-detects which one you're using.

By default, sessions open with three named tabs/windows: `shell` (focused), `editor` (`nvim .`), and `opencode`. The layout is customisable — see [Configuration](#configuration).

## Getting started

```sh
# 1. Set up the shell alias
eval "$(grove init zsh)"   # or bash / fish

# 2. Configure your project directories
grove config edit

# 3. Bring in a repo — clone an existing one…
grove clone git@github.com:your-org/your-repo.git work

#    …or create a brand-new one
grove repo new your-repo work

# 4. Open a worktree + session (interactive)
gv
```

Each repo is stored as a **container directory**: a hidden `.bare/` holding the
git data, and one clean subdirectory per worktree. No bare-repo plumbing in
your way.

## Installation

```sh
cargo install --git https://github.com/seftontycho/grove
```

### From source

If you want to hack on grove locally:

```sh
git clone https://github.com/seftontycho/grove
cd grove
cargo install --path .
```

### Prerequisites

grove requires the following tools to be installed and available on your `$PATH`:

| Tool | Purpose |
|------|---------|
| [git](https://git-scm.com) | Worktree management |
| [zellij](https://zellij.dev), [tmux](https://github.com/tmux/tmux), or [Rex](https://www.superlogical.com/) | Terminal sessions |

grove auto-detects the enclosing multiplexer, including native Rex terminals.
Otherwise it checks `$PATH` in Zellij/tmux/Rex order. You can override this in
the config; Rex can also use `REX_BIN_DIR` or an explicit CLI path.

## Shell integration

grove provides a `gv` shell function for fast access. Add the appropriate line to your shell config:

**Zsh** (`~/.zshrc`):
```sh
eval "$(grove init zsh)"
```

**Bash** (`~/.bashrc`):
```sh
eval "$(grove init bash)"
```

**Fish** (`~/.config/fish/config.fish`):
```sh
grove init fish | source
```

Once set up, `gv` is your daily driver:

```sh
gv              # open a repo+branch interactively
gv myrepo main  # open a specific repo and branch directly
gv -l           # list all active sessions
gv -c           # close the current worktree and session
```

Shell completions are also available:

```sh
# Zsh
grove completions zsh > ~/.zfunc/_grove

# Bash
grove completions bash > /etc/bash_completion.d/grove

# Fish
grove completions fish > ~/.config/fish/completions/grove.fish
```

## Configuration

grove uses a TOML config file, typically at `~/.config/grove/config.toml`.

```toml
shell = "zsh"          # zsh | bash | fish  (auto-detected from $SHELL if unset)
multiplexer = "auto"   # auto | zellij | tmux | rex

[directories]
work = { path = "/Users/you/work" }
oss  = { path = "/Users/you/oss"  }
```

The `multiplexer` field defaults to `"auto"`, which prefers an enclosing Zellij/tmux session, then a native Rex terminal (`TERM_PROGRAM=rex` and `REX_BLOCK`), then installed binaries in Zellij/tmux/Rex order.

### Rex

Set `multiplexer = "rex"` to use Rex-native sessions without nesting Zellij.
Keep Rex.app open and enable **Remote Control** in its settings so Grove can
select sessions. `gv repo branch` creates or reuses the Git worktree and selects
its `repo/branch` Rex session; invoking it again reuses the session and its
running programs. No detach step is needed. `gv -l` lists Rex sessions.

The CLI is found in `REX_BIN_DIR` or on `PATH`. If necessary, add `rex_binary`
with its full executable path to Grove's config (use a stable CLI installation
if available; a versioned app-bundle path may need updating after Rex updates).
When multiple Rex apps are connected, set `rex_client` to the intended app's
label or full client ID from `rex client ls`.

Only a **local Unix-socket Rex server** is supported: run Grove on the same host
as the worktrees. This does not provide a plain-terminal `zellij attach`
equivalent. Existing Zellij/tmux sessions are left alone.

Customize the three tabs with `templates/rex.json` in Grove's config directory
(beside `config.toml`; on macOS this is normally
`~/Library/Application Support/grove`). The template is a JSON array of objects
with `name` and `command` (an argv array), rendered with the same variables as
the other layouts. Use `tojson` for template values:

```jinja
[
  { "name": "shell", "command": [{{ shell | tojson }}, "--login"] },
  { "name": "editor", "command": ["nvim", "."] },
  { "name": "opencode", "command": ["opencode"] }
]
```

Every tab starts in the worktree, with the first tab selected. Commands are
passed as argv, not interpolated shell scripts; explicitly use a shell command
such as `["sh", "-c", "..."]` if needed. If layout creation fails partway,
Grove preserves the new session and reports its ID rather than killing it.
Duplicate labels or ambiguous app targets are refused rather than guessed.

The `[directories]` table defines named locations where grove clones and looks for bare repositories. When you run `grove clone`, you pick which directory to clone into.

```sh
grove config show    # print config path and current contents
grove config edit    # open in $EDITOR
```

## Commands

### `grove open [query] [branch]`

The core command. Opens a worktree and its multiplexer session, creating them if needed.

- If a session already exists, re-attaches to it.
- If a worktree already exists for the branch, reuses it.
- Both `query` and `branch` are fuzzy-interactive if omitted.

```sh
grove open              # fuzzy-select repo, then branch
grove open myrepo       # fuzzy-select branch for myrepo
grove open myrepo main  # go directly to myrepo/main
```

Branch selection includes all remote branches plus an option to create a new branch.

### `grove clone <url> [dir]`

Clones a repository into one of your configured directories, using the `.bare` container layout.

```sh
grove clone git@github.com:org/repo.git work
grove clone https://github.com/org/repo   # interactive directory selection
```

### `grove repo`

Manage tracked repositories.

```sh
grove repo list          # list all repos (name, directory, frecency score, path)
grove repo add <path>    # track an existing repo
grove repo new <name>    # create a new repo in the container layout
grove repo migrate       # upgrade a legacy bare repo to the container layout
grove repo rm <name>     # stop tracking a repo
```

Repos are sorted by **frecency** — a combination of frequency and recency — so your most-used projects always appear at the top of the list.

### `grove tree`

Manage worktrees for a repository.

```sh
grove tree list [repo]              # list all worktrees for a repo
grove tree close [query]            # close a worktree and kill its session
grove tree prune [repo]             # prune stale worktree entries
grove tree prune [repo] --merged    # also remove merged / deleted-upstream branches
```

`grove tree close` handles orphaned sessions in the selected backend, even if the worktree directory has already been removed.

`grove tree prune --merged` additionally removes worktrees whose branch has been merged into the base branch or deleted upstream — cleaning up the worktree, its branch, and its session, while never touching a worktree that has uncommitted or untracked changes. Add `--orphans` to also delete leftover directories git no longer tracks, or `--all` to sweep every repo.

### `grove session`

Manage sessions in the selected backend directly. With Rex, attach selects the
session in its native app rather than attaching a terminal.

```sh
grove session list           # list all active grove sessions
grove session attach <name>  # attach to a session by name
```

Rex sessions are named `<repo>/<branch>` (e.g., `myrepo/main`). Zellij uses
colon-separated names, hash-shortened when necessary; tmux uses hyphens.

### `grove init <shell>`

Print the `gv` shell function. Pipe to your shell config or `eval` directly.

```sh
grove init zsh   # zsh | bash | fish
```

## How it works

grove stores repo metadata in a SQLite database (`~/.local/share/grove/grove.db`). When you open a repo+branch:

1. grove checks whether a worktree exists at `<repo>/<branch>`, creating it if not.
2. grove resolves which multiplexer to use (Zellij, tmux or Rex).
3. grove checks for the selected backend's canonical session name (`repo/branch` for Rex).
4. If the session exists, grove attaches to it. Otherwise, it creates a new session using the layout template.
5. The frecency score for the repo is incremented.

All backends open a session with three named tabs/windows — `shell` (focused), `editor` (`nvim .`), and `opencode` — all with the working directory set to the worktree path.

The layout templates are customisable — place `templates/zellij.kdl`,
`templates/tmux.sh` or `templates/rex.json` beside Grove's `config.toml` to
override the built-in layout. Templates are rendered with
[minijinja](https://github.com/mitsuhiko/minijinja) and have access to
`worktree_path`, `shell`, `session_name`, `repo`, and `branch` variables.

## Contributing

Contributions are welcome. Please open an issue first to discuss significant changes.

```sh
git clone https://github.com/seftontycho/grove
cd grove
cargo build
cargo test
```

## License

MIT
