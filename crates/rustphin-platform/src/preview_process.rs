//! Bounded output from a fixed preview renderer in a private namespace.

use std::{
    io::{self, Read as _},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_setfl},
    io::Errno,
};

pub(crate) const WALL_TIME: Duration = Duration::from_millis(1_500);
const CANCELLATION_POLL: Duration = Duration::from_millis(25);

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    Deadline,
    Cancelled,
    OutputLimit,
    Renderer,
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // The wait also reaps a child that returned just before kill.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A private namespace with no network, no writable folder and nothing but
/// `executable` and the system's libraries. The caller binds what it reads,
/// then gives `--` and the command.
pub(crate) fn namespace(executable: &str) -> Command {
    let mut command = Command::new("/usr/bin/bwrap");
    command.env_clear().args([
        "--unshare-all",
        "--unshare-user",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--disable-userns",
        "--cap-drop",
        "ALL",
        "--ro-bind",
        executable,
        executable,
        "--ro-bind",
        "/usr/lib",
        "/usr/lib",
        "--ro-bind-try",
        "/usr/lib64",
        "/usr/lib64",
        "--ro-bind-try",
        "/lib",
        "/lib",
        "--ro-bind-try",
        "/lib64",
        "/lib64",
        "--ro-bind-try",
        "/etc/ld.so.cache",
        "/etc/ld.so.cache",
        "--dev",
        "/dev",
    ]);
    command
}

/// [`namespace`] with the system's fonts and with limits on time, memory and
/// files, ready for the command. `namespace_arguments` bind what else it reads.
pub(crate) fn sandbox(executable: &str, namespace_arguments: &[&str]) -> Command {
    let mut command = namespace(executable);
    command.args(namespace_arguments);
    command.args([
        "--ro-bind",
        "/usr/bin/prlimit",
        "/usr/bin/prlimit",
        "--ro-bind-try",
        "/usr/share/fonts",
        "/usr/share/fonts",
        "--ro-bind-try",
        "/usr/share/fontconfig",
        "/usr/share/fontconfig",
        "--ro-bind-try",
        "/usr/share/poppler",
        "/usr/share/poppler",
        "--ro-bind-try",
        "/etc/fonts",
        "/etc/fonts",
        "--",
        "/usr/bin/prlimit",
        "--as=536870912:536870912",
        "--cpu=2:2",
        "--core=0:0",
        "--fsize=0:0",
        "--nofile=64:64",
        "--",
    ]);
    command
}

pub fn capture(
    command: Command,
    max_bytes: usize,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, Failed> {
    capture_within(command, max_bytes, cancelled, WALL_TIME)
}

pub(crate) fn capture_within(
    mut command: Command,
    max_bytes: usize,
    cancelled: &AtomicBool,
    time: Duration,
) -> Result<Vec<u8>, Failed> {
    let deadline = Instant::now() + time;
    remaining(deadline, cancelled)?;
    let mut child = Running(
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Failed::Renderer)?,
    );
    let mut stdout = child.0.stdout.take().ok_or(Failed::Renderer)?;
    fcntl_setfl(&stdout, OFlags::NONBLOCK).map_err(|_| Failed::Renderer)?;

    let mut output = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let interval = remaining(deadline, cancelled)?;
        match stdout.read(&mut buffer) {
            Ok(0) => break,
            Ok(bytes) => {
                if bytes > max_bytes - output.len() {
                    return Err(Failed::OutputLimit);
                }
                output.extend_from_slice(&buffer[..bytes]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let timeout = Timespec {
                    tv_sec: 0,
                    tv_nsec: interval.subsec_nanos().into(),
                };
                match poll(&mut [PollFd::new(&stdout, PollFlags::IN)], Some(&timeout)) {
                    Ok(_) | Err(Errno::INTR) => {}
                    Err(_) => return Err(Failed::Renderer),
                }
            }
            Err(_) => return Err(Failed::Renderer),
        }
    }
    loop {
        let interval = remaining(deadline, cancelled)?;
        if let Some(status) = child.0.try_wait().map_err(|_| Failed::Renderer)? {
            return status.success().then_some(output).ok_or(Failed::Renderer);
        }
        std::thread::sleep(interval);
    }
}

fn remaining(deadline: Instant, cancelled: &AtomicBool) -> Result<Duration, Failed> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(Failed::Cancelled);
    }
    deadline
        .checked_duration_since(Instant::now())
        .map(|left| left.min(CANCELLATION_POLL))
        .ok_or(Failed::Deadline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_output_cannot_exceed_the_byte_limit() {
        let mut command = Command::new("/usr/bin/printf");
        command.arg("123456789");
        assert_eq!(
            capture(command, 8, &AtomicBool::new(false)),
            Err(Failed::OutputLimit)
        );
    }

    #[test]
    fn a_renderer_without_output_is_stopped_at_the_deadline() {
        let mut command = Command::new("/usr/bin/sleep");
        command.arg("2");
        assert_eq!(
            capture_within(
                command,
                8,
                &AtomicBool::new(false),
                Duration::from_millis(20)
            ),
            Err(Failed::Deadline)
        );
    }
}
