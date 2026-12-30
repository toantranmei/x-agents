# User guide

The parts of X Agents you will use most. The [Vietnamese guide](vi/huong-dan.md) covers every detail.

## Shortcuts

| Action | macOS | Windows, Linux |
|---|---|---|
| Jump to an agent, worktree, tab, file or command | ⌘J | Ctrl+P |
| New tab | ⌘T | Ctrl+T |
| Open your first agent | ⌥⌘T | Ctrl+Shift+A |
| New worktree | ⌘N | Ctrl+N |
| Add a project | ⌘O | Ctrl+Shift+O |
| Split right, split down | ⌘D, ⇧⌘D | Ctrl+Shift+D, Alt+Shift+D |
| Close the terminal | ⌘W | Ctrl+W |
| Reopen the last closed tab | ⇧⌘T | Ctrl+Shift+T |
| Next, previous pane | ⌘] ⌘[ | Alt+→ Alt+← |
| Go to tab 1 to 9 | ⌘1…9 | Ctrl+1…9 |
| Next, previous worktree | ⌥⌘↓ ⌥⌘↑ | Ctrl+Shift+↓ ↑ |
| Find in the terminal, file or diff | ⌘F | Ctrl+F |
| Search the whole project | ⇧⌘F | Ctrl+Shift+F |
| Changes and commit | ⇧⌘G | Ctrl+Shift+G |
| Commit history | ⇧⌘H | Ctrl+Shift+H |
| File tree | ⇧⌘E | Ctrl+Shift+E |
| Hide the sidebar | ⌘B | Ctrl+Shift+B |
| Zoom the whole app | ⌘+ ⌘- ⌘0 | Ctrl+= Ctrl+- Ctrl+0 |
| Terminal text size | ⌥⌘= ⌥⌘- ⌥⌘0 | Ctrl+Alt+= Ctrl+Alt+- Ctrl+Alt+0 |
| Copy, paste in the terminal | ⌘C ⌘V | Ctrl+C with text selected, Ctrl+V |
| Full screen | ⌃⌘F | F11 |
| Settings | ⌘, | Ctrl+, |

On Windows and Linux, Ctrl+C with nothing selected still interrupts the running program. Ctrl+B, Ctrl+J and Ctrl+O go to the program in the terminal, because agents use them.

Most of them can be changed in *Settings › Shortcuts*.

## Agents and terminals

The **+** next to the tabs opens the menu for agents, terminals, the browser, old agent sessions and commands. Closing the window does not stop anything.

Status icons in the sidebar:

| Icon | Meaning |
|---|---|
| Spinning ring | Working |
| Heartbeat | Has answered, but its background work is still running |
| Question mark | Needs you |
| Red exclamation mark | Stopped by an error |
| Square | You interrupted it |
| Check mark | Done; green until you have looked |
| Dashed ring | Idle |

### Several accounts

Give each account its own command in your shell configuration and it appears in the **+** menu:

```sh
alias claude-work='CLAUDE_CONFIG_DIR=~/.claude-work claude'
```

Codex uses `CODEX_HOME`. The agent asks you to sign in the first time.

### GitHub and GitLab accounts

Settings › Accounts lists the accounts signed in on each machine, as `gh` and `glab` know them. Add another there, then choose which one each project uses. New terminals, chats and bots in that project, and git over https, use that account; other projects and the rest of the machine are not touched. If the chosen account is signed out, the project gets no account at all instead of quietly using a different one. A project that pushes over SSH still uses your SSH key for that part.

From a terminal: `x-agents account`.

### Chat commands

Type `/` to see them. <kbd>Enter</kbd> runs the marked one, <kbd>Tab</kbd> only fills it in.

| Command | What it does |
|---|---|
| `/usage` (`/cost`, `/stats`) | Plan limits, cost, tokens per model |
| `/context` | What fills the context and how much is left |
| `/status`, `/mcp`, `/help` | The session, MCP servers, every command |
| `/model [name]`, `/effort [level]`, `/permissions`, `/plan [task]` | Change how the agent works |
| `/clear` (`/new`), `/resume`, `/rewind`, `/rename <name>` | Start over, open an old chat, go back, name it |
| `/diff`, `/copy`, `/export`, `/memory` | Changes, last answer, whole chat, the instructions file |
| `/login`, `/terminal` | Sign in, continue in a terminal |

Everything else the agent offers, such as `/compact` or your own commands, goes to the agent. Limits per model and the parts of the context come from Claude; Codex reports its limits and the total; Cursor reports neither.

## Links and pictures

Click a web address, a file path or a picture in a terminal to choose how to open it. ⌘ or Ctrl+click opens it right away; add Shift for the second choice. Change this in *Settings › Terminal*.

Claude Code shows pictures by itself in X Agents. After updating from 0.1.4 or earlier, open a new terminal first: terminals that were already open cannot show them. Pictures are also shown for other programs that use Kitty, iTerm2 or Sixel graphics.

### Folders outside the project

Right-click a project and choose *Folders outside the project…*, or use the link button above the file tree. Agents you open afterwards can read and edit those folders, and they appear in the file tree and in search. Nothing is copied. Cursor has no option for extra folders, so it does not get access by itself.

### New worktrees

Files that Git ignores but a new worktree needs can be listed in `.worktreeinclude` at the project root, one path per line, no wildcards. Without that file, X Agents copies `.env*` from the root.

## Another machine

Everything is on one page: *Remote machines* at the top of the sidebar, or *Settings › Remote machines*.

**With a code, without a VPN.** Works between any two of Mac, Windows and Linux.

1. On the machine you want to reach, turn on *Let other machines connect to this one*. Windows asks for administrator rights once. A short code appears.
2. On the other machine open the same page, enter the code and choose *Pair*.

The code works once and expires after 10 minutes. Pairing goes one way; to connect in the other direction, repeat it with the machines swapped. A paired machine can run commands as you, so pair only your own.

Connections are accepted after you close the app, and again after you sign in to the machine. On Windows they also work on the lock screen and right after a restart. A Mac on battery still goes to sleep and cannot be reached then; plugged in, it stays awake.

Watching and controlling the whole screen works when the other machine runs Windows.

**Over SSH:** add the address under *Connect over SSH* on the same page. Sign-in must work with a key and no password.

Projects from each machine have their own section in the sidebar. You can paste images, drop files and open `localhost` links as if the terminal were local.

### Permissions on a Mac

macOS counts whatever runs in a terminal of X Agents as X Agents. Settings › Permissions shows what is allowed and opens the right page of System Settings. Full Disk Access and Notifications are worth turning on; leave the others until a command asks.

### Uninstalling apps on a Windows machine from elsewhere

The Disk page removes apps silently when their uninstaller can. Apps marked *asks on that machine's screen* open their own window there. Apps installed for the whole machine need the Windows permission prompt, on that screen, unless you turn on *Do not ask for permission* in Settings › Remote machines on that machine. While it is on, any program running as you could have an app uninstalled, so it is off by default.

## Bots

The *Bots* section at the top of the sidebar lists them; `+` makes one. A bot is a chat that lasts: it has a home folder with its instructions (`SOUL.md`), its memory (`MEMORY.md`) and skills, and everything it does shows up in its tabs and on its *Overview* page.

- **Items** are the things it tracks for you. One that needs you shows a question with buttons; your answer goes to the chat that asked.
- **Automations** run while the machine is awake and X Agents runs in the background, also with the window closed. Turning one on uses your agent's limit each time, except for plain commands.
- **Workers** are agents it starts for coding. They get their own worktree and report back.
- **Another machine** can do the work: turn it on under *Other machines* in the bots overview, then `--machine <name>`. Branches and files stay on that machine.
- **At the usage limit** it goes on with the accounts or agents you listed in its settings, or waits for the reset.
- **Permission** in its settings decides what it may do without asking. By default it follows the agent's own configuration, so it asks as usual.

From a terminal or an agent: `x-agents bot`, `x-agents worker` and `x-agents auto` print their commands.

## Browser

Install it from *Plugins* at the top of the sidebar (about 125 MB). Agents use the same browser:

```sh
x-agents web help        # every command
x-agents web notes       # read the notes you left on a page
x-agents mcp             # MCP server, for agents without a shell
```

To leave a note, choose the pointer button next to the address bar, click part of the page, write what you want and choose *Give to the agent*. While an agent drives a page, its edge glows and a pointer shows where it clicks. The hand button takes control of that page.

## Command line

Run `x-agents` to list all commands. `x-agents guide` explains to an agent how to open other agents, create worktrees and use the browser. `x-agents time` finds what makes your shell slow to start.
