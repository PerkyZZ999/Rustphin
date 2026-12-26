//! Git's marks beside the entries of a pane (W-288): read off the UI thread
//! when the folder shown changes, when an operation ends and when a window
//! gets the keyboard back, as after a commit in a terminal.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rune::{El, el, icon};
use rustphin_platform::git::{self, Mark, Marks};
use rustphin_view::metrics::size;

use crate::{icons, theme::Theme};

/// A folder that keeps changing is read at most about this often.
const PACE: Duration = Duration::from_secs(1);

type Answer = Arc<Mutex<Option<(PathBuf, Marks)>>>;

/// A reading under way.
struct Reading {
    folder: PathBuf,
    since: Instant,
    cancelled: Arc<AtomicBool>,
}

/// The marks of the folder that a pane shows.
#[derive(Default)]
pub struct GitMarks {
    shown: Option<(PathBuf, Marks)>,
    reading: Option<Reading>,
    last: Option<Instant>,
    stale: bool,
    focus_gains: u64,
    answer: Answer,
}

impl Drop for GitMarks {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl GitMarks {
    fn cancel(&mut self) {
        if let Some(reading) = self.reading.take() {
            reading.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// What was read may be true no more.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Whether nothing is being read or waits to be.
    #[cfg(test)]
    pub fn is_settled(&self) -> bool {
        !self.stale && self.reading.is_none()
    }

    /// Git's mark of the entry `name` of `folder`.
    pub fn of(&self, folder: &Path, name: &[u8]) -> Option<Mark> {
        let (of, marks) = self.shown.as_ref()?;
        (of == folder).then(|| marks.of(name)).flatten()
    }

    /// Takes what was read and reads `folder` again when it is time, only
    /// for a pane that shows; true when the marks shown changed.
    pub fn follow(&mut self, folder: Option<&Path>, wake: Option<&rune::Waker>) -> bool {
        let mut changed = false;
        let answer = self
            .answer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(answer) = answer
            && self
                .reading
                .as_ref()
                .is_some_and(|reading| reading.folder == answer.0)
        {
            self.last = self.reading.take().map(|reading| reading.since);
            changed = self.shown.as_ref() != Some(&answer);
            self.shown = Some(answer);
        }
        let gains = crate::hub::focus_gains();
        if self.focus_gains != gains {
            self.focus_gains = gains;
            self.stale = true;
        }
        let Some(folder) = folder.filter(|_| self.stale) else {
            return changed;
        };
        if self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.folder == folder)
        {
            // It is read once more after this one.
            return changed;
        }
        self.cancel();
        self.stale = false;
        self.read(folder.to_owned(), wake.cloned());
        changed
    }

    fn read(&mut self, folder: PathBuf, wake: Option<rune::Waker>) {
        let same = self.shown.as_ref().is_some_and(|(of, _)| *of == folder);
        let wait = self
            .last
            .filter(|_| same)
            .map_or(Duration::ZERO, |last| PACE.saturating_sub(last.elapsed()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let answer = Arc::clone(&self.answer);
        let (of, stop) = (folder.clone(), Arc::clone(&cancelled));
        let spawned = std::thread::Builder::new()
            .name("rustphin-git".into())
            .spawn(move || {
                std::thread::sleep(wait);
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let marks = git::marks(&of, &stop);
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                *answer.lock().unwrap_or_else(PoisonError::into_inner) = Some((of, marks));
                if let Some(wake) = wake {
                    wake();
                }
            });
        match spawned {
            Ok(_) => {
                self.reading = Some(Reading {
                    folder,
                    since: Instant::now(),
                    cancelled,
                });
            }
            Err(error) => tracing::warn!(%error, "Git's marks were not read"),
        }
    }
}

/// The icon of `mark` beside a name: its form tells it, not its colour alone.
pub fn sign(t: &Theme, mark: Mark) -> El {
    let (glyph, ink, words) = match mark {
        Mark::Modified => (&icons::PENCIL, t.accent, "Changed since the last commit"),
        Mark::New => (&icons::PLUS, t.success, "New: not committed yet"),
        Mark::Ignored => (&icons::BAN, t.text_muted, "Ignored by Git"),
        Mark::Conflicted => (
            &icons::TRIANGLE_ALERT,
            t.danger,
            "In conflict after a merge",
        ),
    };
    el().key("git")
        .role("img")
        .label(words)
        .help(words)
        .child(icon(glyph, size::ICON_SMALL).color(ink))
}
