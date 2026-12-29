# Terminology

One term for each concept. Use the canonical term in documents, commit messages and the interface. The Agent-STE linter reads this file:

```bash
python3 ~/.agents/skills/documentation/agent-ste/scripts/agent_ste_lint.py --glossary docs/terminology.md docs/status.md
```

## Canonical terms

| Canonical | Do not use | Definition |
| --- | --- | --- |
| entry | item (in code and documents), row (except for the drawn line) | One file, folder or link that a folder listing shows. |
| pane | split (as a noun) | One file view in a tab. A split view has 2 panes. |
| view mode | layout | Icons, Compact, Details or Columns. |
| tab | - | A pane, or a split view of 2 panes, in the tab strip. |
| place | bookmark (except for KDE's `user-places.xbel` format) | A location in the places panel: a folder, a remote address or a device. |
| network folder | remote location | A place with the address of a folder on another computer (`sftp://`, `smb://` and others). It is listed under Remote and opens through kio-fuse. |
| place group | category | A named, foldable set of places. Rustphin saves it in its own file (D-008). |
| places panel | sidebar | The panel on the left side of the window. |
| quick preview | popup, overlay | The card that Space opens over the window. |
| Preview panel | side preview, inspector | The optional panel on the right side that follows the selected entry. |
| Browse Archive | archive viewer | The read-only dialog that lists the members of an archive. |
| Disk Usage | disk analyser, treemap (for the dialog) | The dialog that ranks the entries of a folder by their space on the disk. |
| map | treemap (in the interface) | The view of Disk Usage that draws each entry as an area. |
| member | archive entry, file (alone) | One entry inside an archive. |
| operation | job | A copy, move, link, trash, delete, rename, compress, extract or change of permissions that the operation engine runs. |
| operation engine | file manager core | The code in `rustphin-core` (`ops`) that runs every change to files (D-011). |
| notice | toast, snackbar | The line at the bottom of the window that reports an operation or a problem. |
| notification | desktop notice | The message that the desktop shows when a long operation ends while no Rustphin window has the keyboard. |
| paused | stopped, suspended | The state of a copy or a move that waits until the user resumes it. Stop ends an operation. |
| Git status mark | badge, overlay | The icon beside an entry that is changed, new, ignored or in conflict in its Git repository. |
| contents search | full-text search, content index | The search for text inside files. It reads the files and keeps no index. |
| tray | drawer, shelf, basket | The line that holds entries from any folder, to copy or move them together (W-305). |
| own key | custom shortcut, override | A key that the user gives a command in Settings, Shortcuts. |
| gate | checks (alone) | `rust-tc doctor`. A task is complete only when the gate passes. |
| isolated session | test desktop | A KWin session that kwin-mcp starts with its own home folder and session bus. |
| trial build | deployment | The release build that the maintainer uses each day. |
| maintainer | user (for this person), author | The owner of the project. |
| user | - | A person who uses Rustphin. |
| work item | ticket, task (as a noun for W-nnn) | A unit of work with a number `W-nnn`. |
| requirement | spec, feature request | A capability with a number `R-nnn` in [requirements.md](requirements.md). |
| decision | ADR | A locked choice with a number `D-nnn` in [decisions.md](decisions.md). |
| slice | milestone, sprint | A planned group of work with a number such as `S13` in [requirements.md](requirements.md). |
| scenario | test case (for a manual check) | A UI check with an ID such as `AB6` in [testing.md](testing.md). |
| RUNE | Rune (in prose) | The UI toolkit (D-042). |
