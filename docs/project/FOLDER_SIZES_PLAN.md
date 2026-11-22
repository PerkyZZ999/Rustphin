# Plan: folder sizes in the Size column (W-189)

Asked by the maintainer on 2026-11-22: show each folder's size in the Size
column, calculated fast enough to feel good.

**Status: researched and proposed on 2026-11-22. Waiting for the maintainer's
approval; nothing here is built.**

## In short

Count every child folder at once on an idle-priority thread pool of its own,
splitting very large folders between threads, and show each total as it
arrives, remembering it for the run. Measured here, that is 12–13 times as
fast as the walk Properties does today, and for folders already in the
kernel's cache every size arrives in 45–120 ms, even for `/usr`'s 650,000
files. It needs no daemon, index, root or new dependency.

## What was measured

A throwaway C program totalled every child folder of a folder, read-only,
with the kernel's cache warm; medians of three runs on the maintainer's
machine (16 threads, NVMe).

| Method | `/usr` (btrfs, 651k files) | `/usr/share` (269k) | `/usr/lib` (275k) | build folder (XFS, 571k, 500k in one folder) |
|---|---|---|---|---|
| GNU `du -s` | 1,336 ms | — | — | — |
| one thread, full paths (Properties today) | 1,379 | 567 | 607 | 815 |
| one thread, relative to the open folder (as Dolphin) | 1,062 | 418 | 495 | 639 |
| io_uring, one ring | 1,010 | 359 | 494 | 368 |
| io_uring, 8 rings | 198 | 88 | 99 | 247 |
| 8 threads | 175 | 78 | 71 | 530 |
| 16 threads | 118 | 61 | 53 | 530 |
| 32 threads | 130 | 62 | 58 | 542 |
| **16 threads, large folders split** | **117** | **44** | **54** | **63** |
| **the same at idle priority** | **114** | **48** | **53** | **64** |

- The first folder's size arrived within 0.1–1.2 ms, half of them within
  0.3–27 ms. A folder the size of this repository's `crates` took 0.4 ms.
- More threads than the processor has gain nothing.
- A plain pool cannot speed up one huge flat folder (530 ms): its listing
  must be split between the threads (63 ms).
- io_uring used 1.5–2 times the CPU time and was slower than the threads.
- Idle priority cost nothing on a quiet machine. Its effect on frame times
  has not been measured.
- Memory stayed under 10 MB.
- **Not measured: a cold cache** (dropping it needs root), ext4, spinning
  disks and network filesystems. One indication: a first pass over `/var/lib`
  (72k files) took 249 ms and the second 17 ms, so expect the first visit
  after a boot to be some 15 times slower or worse.

## What others do

- **Dolphin** (its `kdirectorycontentscounterworker.cpp`, read 2026-11-22):
  one thread for all views; stops silently at 10 levels (0.9% of `/usr`'s
  bytes are deeper); counts a hard link each time; reports every 200 ms;
  stays on one filesystem; trusts a cached total while the folder's own
  time is unchanged, which misses a file growing deeper inside.
- **gdu, dua, diskus**: parallel walks of the same kind. Their own published
  tables show about 2–10 times `du`, most on a cold cache.

## Shortcuts that do not work

| Idea | Why not |
|---|---|
| Believe a total until the folder's time changes | the time changes only when its direct entries do |
| Watch every folder below with inotify | one watch a folder, from a limit shared by all the user's programs (524,288 here), and slow to set up |
| fanotify on the whole filesystem | needs `CAP_SYS_ADMIN` |
| btrfs quota groups | per subvolume, not per folder; an administrator must switch them on; btrfs only |
| An index or daemon | work while nobody looks, and a file of the user's folder names to keep (PRIVACY.md) |

## Proposed behaviour

- **Setting:** Settings, Views, "Folder sizes": Calculate (proposed default)
  or Off (the dash, as today).
- **When:** the details view with the Size column on, or a sort by size.
  The rows in view are counted first, then the others. Leaving the folder
  cancels what is left.
- **While counting:** a folder that takes over 100 ms shows its running
  total with an ellipsis ("1.2 GiB…") five times a second. No spinner.
- **Again:** a folder seen before in this run shows its last total at once
  and is recounted behind it. Kept in memory only, for at most 100,000
  folders. Rustphin's own operations, Reload and a change the open folder's
  watch reports also recount.
- **What a size is:** the bytes of the files inside, hidden ones included,
  no depth limit; a hard link once for each folder counted; links not
  followed; other filesystems below not entered. Properties gives the same
  number, through the same walk.
- **Honest gaps:** a total with folders that could not be read shows "+"
  after it and says why in its tooltip. Network and FUSE folders, `/proc`
  and `/sys`, the trash and administrator mode keep the dash.
- **Sorting by size:** folders take their places once every total is in, so
  rows do not jump under the pointer.

## Where the code goes

- `rustphin-platform`: the walk (`openat`, `getdents`, `statx` through
  rustix, already a dependency) with its pool, cancelling, idle priority and
  the filesystem check; Properties' `folder_size` becomes a caller of it.
- `rustphin-core`: totals beside the details, and the sort by them, given
  through a trait as `Trash` is.
- `rustphin-view`: the words and the setting; `rustphin`: draws them.

## Proposed requirement R-025

- [ ] With a warm cache every child's size of a 500,000-file tree shows
  within 250 ms on the maintainer's machine, a folder under 10,000 files
  within 50 ms.
- [ ] Totals equal `du -s --apparent-size` less the folders' own sizes, on
  fixtures with hard links, links, unreadable folders and deep trees.
- [ ] Leaving a folder stops its counting within 50 ms.
- [ ] While counting, scrolling keeps R-101 (at most 5% dropped frames) and
  R-102's memory limits hold.

## Order of work

1. The walk, with fault and equality tests, and Properties on it; benchmark.
2. Totals in the model, the sort, the remembered totals.
3. The column, the setting, scenarios on screen, the scroll benchmark while
   counting.

## For the maintainer

Approve as written, or change any of these proposals:

1. **On by default** (proposed), or off until switched on.
2. **The size of the contents** (proposed; matches the Size of files), or
   the space used on disk (differs with compression and sparse files).
3. **Local disks only** (proposed), or network folders too.
