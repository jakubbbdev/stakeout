# stakeout

Watch your coding agents work. Live diffs, activity and conflicts in one terminal window.

![stakeout showing three agents, their changed files and a live diff](assets/demo.gif)

When several agents work on the same repository, it gets hard to tell who is changing what. stakeout reads their session logs and shows you, as it happens. It also warns you when two agents edit the same file, even if they work in different git worktrees.

## Features

- **Live diffs** with syntax highlighting that follow the latest change
- **Conflict warnings** across agents and worktrees, before you merge
- **Activity per agent**, including subagents
- **No setup**: no hooks, no config, no account
- **Local and read-only**: it makes no network requests and never changes your files

## Installation

### Windows

Download [stakeout-setup.exe](https://github.com/jakubbbdev/stakeout/releases/latest/download/stakeout-setup.exe) and run it. It needs no administrator rights and adds "Open with stakeout" to the context menu of folders. The setup is not code-signed yet, so Windows may ask you to confirm that you want to run it.

Or in PowerShell:

```powershell
irm https://raw.githubusercontent.com/jakubbbdev/stakeout/main/install.ps1 | iex
```

### Linux and macOS

```sh
curl -fsSL https://raw.githubusercontent.com/jakubbbdev/stakeout/main/install.sh | sh
```

Both scripts pick the right binary for your system and verify its checksum. They install to `%LOCALAPPDATA%\Programs\stakeout` on Windows and to `~/.local/bin` elsewhere. Set `INSTALL_DIR` to change that, and run the same command again to update.

### Cargo

```sh
cargo install --locked --git https://github.com/jakubbbdev/stakeout
```

Binaries are also available on the [releases page](https://github.com/jakubbbdev/stakeout/releases). stakeout needs `git` and a terminal with true color support, such as Windows Terminal, kitty, Ghostty or iTerm2.

## Usage

Run it inside a repository and keep it open next to your agents:

```sh
stakeout
```

Try it without any agents:

```sh
stakeout --demo
```

| Option | Description |
| --- | --- |
| `[PATH]` | Repository to watch, defaults to the current directory |
| `--since <MINUTES>` | Past activity to show, also the conflict window. Default: 15 |
| `--logs <DIR>` | Session log directory, can be repeated |
| `--demo` | Preview with simulated agents |

| Key | Action |
| --- | --- |
| `Up` `Down` or `k` `j` | Select a file |
| `Tab` | Switch between the versions of different worktrees |
| `Space` `u` | Scroll down and up |
| `f` | Follow the latest change |
| `c` | Clear the file list |
| `q` | Quit |

## Supported agents

stakeout currently supports Claude Code. Support for other agents that write session logs is welcome as a contribution, and [`src/sessions.rs`](src/sessions.rs) is the place to start.

## How it works

stakeout follows the session logs in your home directory and picks out the files each agent reads and edits. Failed edits are ignored. For shell commands, it compares the modification times of uncommitted files with the time the command ran. If you edit a file yourself while an agent runs a command in the same worktree, that change can be credited to the agent.

Diffs show uncommitted changes against `HEAD`.

## Contributing

Issues and pull requests are welcome. Before you open one, please run:

```sh
cargo fmt
cargo clippy --all-targets
cargo test
```

## License

[MIT](LICENSE)
