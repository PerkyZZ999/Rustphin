Linux: the first character the bundled fonts lack blocks the thread laying out text for 240–400 ms (fontconfig collection built there, per thread)

## What happens

In Rustphin, a file manager built on Rune, the first file name in a process that holds a character none of the bundled fonts has (a symbol such as ☃, or CJK such as 漢) stalls that frame's commit for a quarter to almost half a second. A previewed text file does the same. It happens once per thread, which for an app is once per process: the UI thread.

Measured on `dacf5d89` (Linux, KDE Plasma 6, release-profile dependencies), with a headless `Runtime` laying out one `text(...)` and timing the first `frame`. Each line is a fresh process:

| First text of the process | First frame |
|---|---|
| `plain` | 0.8 ms |
| `arrow →` | 1.0 ms |
| `check ✓` | 1.9 ms |
| `snow ☃` | 304 ms |
| `han 漢` | 239 ms |
| `again ☃ 漢` as the very first text | 397 ms |
| `again ☃ 漢` after `snow ☃` | 22 ms |

Arrows and check marks are fast now: the bundled faces cover them (on an earlier revision, `c6df83fe`, `→` cost about 270 ms too). Anything they don't cover pays the system collection's build on first use, plus a few tens of milliseconds per new fallback family afterwards.

## Why

`rune-text/src/fonts/system_fonts/fontconfig.rs` keeps the system collection in a `thread_local!` built on first use:

```rust
thread_local! {
    static SYSTEM: std::cell::RefCell<Option<Collection>> = const { std::cell::RefCell::new(None) };
}

fn with_system<R>(f: impl FnOnce(&mut Collection) -> R) -> R {
    SYSTEM.with_borrow_mut(|system| f(system.get_or_insert_with(|| Collection::new(CollectionOptions { shared: false, system_fonts: true }))))
}
```

`fallback_family_files` (and `family_files`, `monospace`, `emoji`, `installed_families`) reach it through `with_system`, so the first fallback lookup builds fontique's whole system collection on the thread asking, which during layout is the UI thread. Because it is per thread and nothing public fills it, an app cannot warm it on a worker beforehand: building it on another thread builds that thread's copy only.

## What would fix it

1. One collection per process instead of per thread: behind a `Mutex` (or fontique's `shared: true` with a per-thread handle), so a build on any thread serves them all.
2. A public call that builds it ahead of time, for example `rune::text::prewarm_system_fonts()`, which an app can run on a background thread at start-up. If layout needs it before the warm-up is done, it waits for that build rather than starting a second one.

With both, the first frame that needs fallback finds the collection ready and pays only the fallback family's own load, the 20–90 ms seen above for a second character, which could also move off the UI thread later. An app that never sets `prewarm` behaves as it does today.

I can send a pull request for (1) and (2) if this direction suits you.

## Reproduce

```rust
use rune::{Env, Runtime, col, text};
use std::time::Instant;

fn view(words: &String, _: &mut rune::Cx<String>) -> rune::El {
    col().child(text(words.clone()))
}

fn main() {
    let words = std::env::args().nth(1).unwrap_or_else(|| "snow ☃".into());
    let mut rt = Runtime::new(words, view, (400.0, 200.0), Env::new(true, 1.0));
    let started = Instant::now();
    rt.frame(0.0);
    println!("first frame {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
}
```

Run it once with `plain` and once with `☃`, each in a new process.
