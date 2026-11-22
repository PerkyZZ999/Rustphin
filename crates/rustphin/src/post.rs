//! Work handed to the UI thread from any other, as the Qt app's `post.rs`
//! queues it onto the Qt thread: a worker reads a file, asks a D-Bus service
//! or mounts a volume, then posts what to do with the answer, and the window
//! runs it in its next `poll`.

use crate::app::Ui;

/// A change to a window's state `S`, made on the UI thread.
pub type Job<S = Ui> = Box<dyn FnOnce(&mut S) + Send>;

/// The window's end of the queue.
pub struct Inbox<S = Ui> {
    jobs: flume::Receiver<Job<S>>,
    poster: Poster<S>,
}

/// What a worker holds to post to the window: cheap to clone, `Send`.
pub struct Poster<S = Ui> {
    jobs: flume::Sender<Job<S>>,
    wake: Option<rune::Waker>,
}

impl<S> Clone for Poster<S> {
    fn clone(&self) -> Self {
        Self {
            jobs: self.jobs.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl<S: 'static> Inbox<S> {
    /// A queue whose posts wake the window through `wake` (none in tests,
    /// which run `poll` themselves).
    pub fn new(wake: Option<rune::Waker>) -> Self {
        let (jobs, inbox) = flume::unbounded();
        Self {
            jobs: inbox,
            poster: Poster { jobs, wake },
        }
    }

    /// Something workers post with.
    pub fn poster(&self) -> Poster<S> {
        self.poster.clone()
    }

    /// Takes the jobs posted so far, to run on `ui`; true when there were.
    pub fn take(&self) -> Vec<Job<S>> {
        self.jobs.try_iter().collect()
    }
}

impl<S: 'static> Poster<S> {
    /// Runs `job` on the window in its next `poll`; false once the window
    /// has gone.
    pub fn post(&self, job: impl FnOnce(&mut S) + Send + 'static) -> bool {
        let sent = self.jobs.send(Box::new(job)).is_ok();
        if sent && let Some(wake) = &self.wake {
            wake();
        }
        sent
    }

    /// Runs `work` on a thread of its own, then `then` with its answer on the
    /// window.
    pub fn spawn<T: Send + 'static>(
        &self,
        name: &str,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut S, T) + Send + 'static,
    ) {
        let poster = self.clone();
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let answer = work();
                poster.post(move |ui| then(ui, answer));
            });
        if let Err(error) = spawned {
            eprintln!("rustphin: {name} could not start: {error}");
        }
    }
}
