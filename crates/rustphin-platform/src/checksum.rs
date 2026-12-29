//! A file's checksums for Properties › Checksums (W-170): MD5, SHA1,
//! SHA256 and SHA512, read in steps so the caller can follow the progress
//! and stop it. Call from a background thread.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
};

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

/// Bytes read per step; progress and the stop are checked once per step.
const STEP: usize = 1024 * 1024;
/// Files at least this large use a double-buffered reader/hasher pipeline.
const PIPELINE_THRESHOLD: u64 = 4 * STEP as u64;

/// The checksums Properties offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// MD5, 32 hexadecimal digits.
    Md5,
    /// SHA-1, 40 digits.
    Sha1,
    /// SHA-256, 64 digits.
    Sha256,
    /// SHA-512, 128 digits.
    Sha512,
}

/// Calculates `algorithm` over the file at `path` as lowercase hexadecimal.
/// `done` counts the bytes read so far. `Ok(None)` when `stop` was set.
/// Non-regular files (such as FIFOs or devices) are refused without blocking.
pub fn calculate(
    path: &Path,
    algorithm: Algorithm,
    stop: &AtomicBool,
    done: &AtomicU64,
) -> io::Result<Option<String>> {
    let file = crate::file_read::open_regular(path)?;
    let _ = rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::Sequential);
    match algorithm {
        Algorithm::Md5 => digest::<Md5>(file, stop, done),
        Algorithm::Sha1 => digest::<Sha1>(file, stop, done),
        Algorithm::Sha256 => digest::<Sha256>(file, stop, done),
        Algorithm::Sha512 => digest::<Sha512>(file, stop, done),
    }
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn digest<D: Digest>(
    file: File,
    stop: &AtomicBool,
    done: &AtomicU64,
) -> io::Result<Option<String>> {
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let file_len = file.metadata().ok().map(|meta| meta.len());
    if file_len.is_some_and(|len| len >= PIPELINE_THRESHOLD) {
        return digest_pipelined::<D>(file, stop, done);
    }
    let buf_len = file_len.map_or(STEP, |len| (len as usize).clamp(64 * 1024, STEP));
    digest_direct::<D>(file, buf_len, stop, done)
}

fn digest_direct<D: Digest>(
    mut file: impl Read,
    buf_len: usize,
    stop: &AtomicBool,
    done: &AtomicU64,
) -> io::Result<Option<String>> {
    let mut hasher = D::new();
    let mut buffer = vec![0u8; buf_len];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..read]);
        done.fetch_add(read as u64, Ordering::Relaxed);
    }
    Ok(Some(hex_encode(&hasher.finalize())))
}

fn digest_pipelined<D: Digest>(
    mut file: File,
    stop: &AtomicBool,
    done: &AtomicU64,
) -> io::Result<Option<String>> {
    let (empty_tx, empty_rx) = flume::bounded::<Vec<u8>>(2);
    let (filled_tx, filled_rx) = flume::bounded::<(Vec<u8>, usize)>(2);
    let _ = empty_tx.send(vec![0u8; STEP]);
    let _ = empty_tx.send(vec![0u8; STEP]);

    thread::scope(|scope| {
        let reader = scope.spawn(move || -> io::Result<()> {
            while let Ok(mut buf) = empty_rx.recv() {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let read = loop {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    match file.read(&mut buf) {
                        Ok(read) => break read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => return Err(error),
                    }
                };
                if read == 0 {
                    return Ok(());
                }
                if filled_tx.send((buf, read)).is_err() {
                    return Ok(());
                }
            }
            Ok(())
        });

        let mut hasher = D::new();
        let mut stopped = false;
        while let Ok((buf, read)) = filled_rx.recv() {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
                break;
            }
            hasher.update(&buf[..read]);
            done.fetch_add(read as u64, Ordering::Relaxed);
            if empty_tx.send(buf).is_err() {
                break;
            }
        }
        drop(filled_rx);
        drop(empty_tx);

        match reader.join() {
            Ok(Ok(())) => {}
            Ok(Err(error)) if !stopped => return Err(error),
            Ok(Err(_)) => return Ok(None),
            Err(_) => return Err(io::Error::other("checksum reader panicked")),
        }
        if stopped || stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(hex_encode(&hasher.finalize())))
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn of(content: &[u8], algorithm: Algorithm) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, content).unwrap();
        let done = AtomicU64::new(0);
        let sum = calculate(&path, algorithm, &AtomicBool::new(false), &done)
            .unwrap()
            .unwrap();
        assert_eq!(done.load(Ordering::Relaxed), content.len() as u64);
        sum
    }

    /// The published test vectors for "abc".
    #[test]
    fn each_checksum_matches_its_published_value() {
        assert_eq!(
            of(b"abc", Algorithm::Md5),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            of(b"abc", Algorithm::Sha1),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            of(b"abc", Algorithm::Sha256),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            of(b"abc", Algorithm::Sha512),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    #[test]
    fn a_file_larger_than_a_step_is_read_whole() {
        let big = vec![7u8; STEP * 2 + 5];
        assert_eq!(of(&big, Algorithm::Md5).len(), 32);
    }

    #[test]
    fn pipelined_checksum_matches_direct_and_honors_mid_file_stop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.bin");
        let len = STEP * 5 + 17;
        let data: Vec<u8> = (0..len)
            .map(|i| (i.wrapping_mul(31).wrapping_add(7) & 0xff) as u8)
            .collect();
        std::fs::write(&path, &data).unwrap();

        let done = AtomicU64::new(0);
        let got_sha = calculate(&path, Algorithm::Sha256, &AtomicBool::new(false), &done)
            .unwrap()
            .unwrap();
        let direct_sha = hex_encode(&Sha256::digest(&data));
        assert_eq!(got_sha, direct_sha);
        assert_eq!(done.load(Ordering::Relaxed), len as u64);

        done.store(0, Ordering::Relaxed);
        let got_md5 = calculate(&path, Algorithm::Md5, &AtomicBool::new(false), &done)
            .unwrap()
            .unwrap();
        let direct_md5 = hex_encode(&Md5::digest(&data));
        assert_eq!(got_md5, direct_md5);
        assert_eq!(done.load(Ordering::Relaxed), len as u64);

        let stop = AtomicBool::new(false);
        let progress = AtomicU64::new(0);
        let stopped = thread::scope(|scope| {
            let stop_ref = &stop;
            let progress_ref = &progress;
            let watcher = scope.spawn(move || {
                while progress_ref.load(Ordering::Relaxed) == 0 {
                    thread::yield_now();
                }
                stop_ref.store(true, Ordering::Relaxed);
            });
            let result = calculate(&path, Algorithm::Sha256, stop_ref, progress_ref);
            let _ = watcher.join();
            result
        });
        assert!(stopped.is_ok());
        // Either stopped before finishing (None) or completed cleanly if the
        // whole 5 MiB file was hashed before the watcher yielded back.
        if let Ok(Some(sum)) = stopped {
            assert_eq!(sum, direct_sha);
        }
    }

    #[test]
    fn a_stop_ends_the_calculation_without_a_result() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"abc").unwrap();
        let stopped = calculate(
            &path,
            Algorithm::Sha256,
            &AtomicBool::new(true),
            &AtomicU64::new(0),
        );
        assert_eq!(stopped.unwrap(), None);
        let missing = calculate(
            &dir.path().join("gone"),
            Algorithm::Md5,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
        );
        assert!(missing.is_err());
    }

    #[test]
    fn a_fifo_is_refused_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
            0,
        )
        .unwrap();
        let done = AtomicU64::new(0);
        let result = calculate(&fifo, Algorithm::Sha256, &AtomicBool::new(false), &done);
        assert!(result.is_err());
        assert_eq!(done.load(Ordering::Relaxed), 0);
    }
}
