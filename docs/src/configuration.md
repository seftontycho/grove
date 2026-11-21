# Configuration

grove is configured via a TOML file. Run `grove config show` to see its location, or `grove config edit` to open it in your `$EDITOR`.

## Example config

```toml
shell = "zsh"
multiplexer = "auto"

[directories]
work = { path = "/Users/you/work" }
oss  = { path = "/Users/you/oss"  }
```

## Fields

### `shell`

The shell to use inside new sessions.

- **Type:** string — `zsh` | `bash` | `fish`
- **Default:** auto-detected from the `$SHELL` environment variable (falls back to `zsh`)

```toml
shell = "zsh"
```

### `multiplexer`

Which terminal multiplexer backend grove should use.

- **Type:** string — `auto` | `zellij` | `tmux` | `rex`
- **Default:** `auto`

| Value | Behaviour |
|-------|-----------|
| `auto` | Prefer enclosing Zellij/tmux, then native Rex (`TERM_PROGRAM=rex` and `REX_BLOCK`), then binaries on `$PATH` in Zellij/tmux/Rex order |
| `zellij` | Always use zellij |
| `tmux` | Always use tmux |
| `rex` | Use a local Rex server and select sessions in the native app (requires Remote Control) |

```toml
multiplexer = "tmux"
```

### `rex_binary` and `rex_client`

Optional top-level strings, used only by the Rex backend:

```toml
multiplexer = "rex"
# rex_binary = "/absolute/path/to/rex"
# rex_client = "my-mac"
```

`rex_binary` overrides CLI discovery through `REX_BIN_DIR` and `PATH`. Prefer
a stable executable path rather than a versioned bundle if available.
`rex_client` selects a connected app by its exact label or full ID. Without it
(or `REX_CLIENT`), Grove requires exactly one connected app rather than guessing.
The app must have Remote Control enabled. Grove pins subsequent CLI calls to
the verified local Unix-socket endpoint; remote servers are refused because
worktree paths are local.

Rex session labels are `repo/branch`; commands target their stable IDs after
lookup. Existing sessions are selected without recreating their tabs. Partial
layout failures preserve the newly created session for inspection.

### `[directories]`

A map of named directory entries. Each key is a short label; each value has a `path` field pointing to a directory on disk where grove will clone and look for bare repositories.

```toml
[directories]
work = { path = "/Users/you/work" }
oss  = { path = "/Users/you/oss"  }
```

You can have as many entries as you like. Paths that do not exist or are not directories will produce a warning on startup but will not prevent grove from running.

## Custom layout templates

grove also looks for layout template overrides in the config directory:

| File | Purpose |
|------|---------|
| `~/.config/grove/templates/zellij.kdl` | Custom zellij layout |
| `~/.config/grove/templates/tmux.sh` | Custom tmux layout script |
| `~/.config/grove/templates/rex.json` | Rex tabs: JSON array of `name`/`command` objects |

Paths above use the common Linux config location. On macOS, use
`~/Library/Application Support/grove/templates/`; `grove config show` reports
the actual config directory. Rex commands are argv arrays (not shell strings);
see the README's Rex example.

See [Session Layout](./reference/layout.md) for full details.
