# Parser fuzzing

Run from the repository root through Rust-Toolchain:

```sh
rust-tc fuzz uri
rust-tc fuzz places
rust-tc fuzz desktop
rust-tc fuzz images
rust-tc fuzz admin_entry
rust-tc fuzz archive_entry
rust-tc fuzz service_menu
rust-tc fuzz git_status
rust-tc fuzz ebook
```

Each campaign defaults to 30 seconds after compilation, a 4,096-byte input
limit, a five-second per-input timeout, a 2 GiB RSS limit and seed 7501. An
optional second argument changes the campaign duration, for example
`rust-tc fuzz images 60`. Requires nightly Rust and `cargo-fuzz`.

- `uri`: byte-preserving URI/list round trips, local-path validation and safe
  filename display.
- `places`: malformed XML plus add/remove/rename/hide contracts through the
  shared places parser. Successful edits must remain readable with their
  intended bookmark values; a panic or lost bookmark is a failure.
- `desktop`: shortcut classification and Exec argument parsing. Uses only a
  generated temporary `.desktop` file; never invokes a launch API. Command
  arguments must be NUL-free, and parsing must preserve the source bytes.
- `images`: thumbnail generation and malformed image handling in a fresh
  temporary source/cache. Success must be discoverable through cache lookup;
  failure must create a failure marker; source bytes must remain unchanged. The
  quick preview's decode of the same bytes (upright, W-181a) must stay inside
  the room it is given.
- `admin_entry`: entries from KDE's kio-admin helper (KIO `UDSEntry` in Qt's
  `QDataStream` layout, W-098). Any input must decode or be refused without a
  panic; an accepted entry must have a plain name (not empty, no `/`),
  permission bits only, and valid nanoseconds. Seeds are entries KIO 6.31
  itself wrote.
- `archive_entry`: archive entries are untrusted (W-111, D-032). A first byte
  below 128 checks the entry rules: an accepted name is relative with only
  plain parts (no `..`, no root), and a link accepted as staying inside never
  starts at the root and has no `..` after a name (W-133). Otherwise the rest
  is handed to the reader of one of the seven formats Rustphin reads itself
  (ZIP, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, TAR.ZST, 7Z), which must read or refuse
  it without panicking, reading at most 64 KiB of each entry. Other formats
  go to libarchive in the application; this target does not fuzz it.
  Seeds: a plain name with a climbing link target, a name with `..`, a ZIP
  and a TAR.
- `service_menu`: KDE service menu files (W-180a, R-022). An accepted menu has
  at most 100 rows and names without control characters; the commands built
  for its actions (never started) name an absolute or a bare program and hold
  no NUL. Seeds: a menu for folders and one in the older service-type form.
- `git_status`: the answer of `git status` (W-288), whose paths come from the
  repository. The first line of the input is the folder. A path with a slash is
  never an entry of it. Seed: an answer with each kind of record.
- `ebook`: the package document of an EPUB book (W-310), which names the cover.

Reviewed starting inputs live in `seeds/`. The command copies them into the
ignored mutable `corpus/`; libFuzzer discoveries and crashes stay in ignored
`corpus/` and `artifacts/`. Convert findings into small regression tests beside
the affected parser before fixing them, and retain useful new seeds. These
short campaigns are evidence within their input/time bounds, not proof that
every parser input is safe or that image decoding has a wall-clock deadline.

The independent workspace keeps libFuzzer out of the application build.
`rust-tc doctor` includes `fuzz-check`: the harness's formatting, Clippy with
warnings denied, and `cargo-deny` with the application's `deny.toml`. It does
not run campaigns; run those explicitly after relevant parser changes. The
fuzz lockfile starts from the application versions; harness-only dependency
updates are reviewed separately. The harness depends on `rustphin-core` and
`rustphin-platform` only; no UI toolkit is linked into it.
