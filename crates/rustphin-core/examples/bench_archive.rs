//! Benchmarks archive extraction, archive compression, file copying, name
//! filtering and selection focus lookups through `rustphin-core`.
//!
//! Usage: `bench_archive <work_dir>`
//!
//! Creates deterministic synthetic datasets inside `<work_dir>`, runs each
//! workload through [`Operations`], and removes its temporary extraction
//! outputs after each run.

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use rustphin_core::{
    DirectoryModel, ModelEvent, NameFilter, RealFs, Selection,
    archive::{Format, Level, NoForeignReader},
    ops::{Finished, Layout, NoTrash, OpEvent, Operations, Request},
};

const SMALL_FILES: usize = 2_000;
const SMALL_DIRS: usize = 40;
const LARGE_FILES: usize = 16;
const LARGE_FILE_BYTES: usize = 2 * 1024 * 1024;
const SINGLE_LARGE_BYTES: usize = 32 * 1024 * 1024;
const SEVENZ_FILES: usize = 500;
const COPY_FILES: usize = 1_000;

fn fill_pattern(seed: usize, len: usize) -> Vec<u8> {
    // Semi-compressible realistic payload (~50% compression ratio): mixes
    // structured ASCII words with pseudo-random bytes so codecs do real work.
    let mut out = Vec::with_capacity(len);
    let mut x = (seed as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1);
    let words = [
        b"rustphin-archive-entry-payload-data " as &[u8],
        b"2026-12-05T16:45:00Z INFO listing completed ",
        b"filename=document_report_final_v2.txt size=4096 ",
        b"checksum=a1b2c3d4e5f60718293a4b5c6d7e8f90\n",
    ];
    let mut step = 0usize;
    while out.len() < len {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let remain = len - out.len();
        if step.is_multiple_of(3) {
            let bytes = x.to_le_bytes();
            out.extend_from_slice(&bytes[..remain.min(bytes.len())]);
        } else {
            let word = words[((x >> 32) as usize) % words.len()];
            out.extend_from_slice(&word[..remain.min(word.len())]);
        }
        step += 1;
    }
    out
}

fn prepare_small_tree(
    root: &Path,
    count: usize,
    dirs: usize,
    file_size: usize,
) -> Result<(), Box<dyn Error>> {
    if root.exists() {
        fs::remove_dir_all(root)?;
    }
    fs::create_dir_all(root)?;
    for d in 0..dirs {
        fs::create_dir_all(root.join(format!("dir_{d:02}")))?;
    }
    for i in 0..count {
        let dir = root.join(format!("dir_{:02}", i % dirs));
        let data = fill_pattern(i, file_size + (i % 512));
        fs::write(dir.join(format!("file_{i:05}.txt")), data)?;
    }
    Ok(())
}

fn prepare_large_tree(root: &Path, count: usize, file_size: usize) -> Result<(), Box<dyn Error>> {
    if root.exists() {
        fs::remove_dir_all(root)?;
    }
    fs::create_dir_all(root)?;
    for i in 0..count {
        let data = fill_pattern(10_000 + i, file_size);
        fs::write(root.join(format!("chunk_{i:02}.log")), data)?;
    }
    Ok(())
}

fn run_op(
    ops: &Operations,
    events: &flume::Receiver<OpEvent>,
    request: Request,
) -> Result<(Duration, usize), Box<dyn Error>> {
    let start = Instant::now();
    let id = ops.start(request);
    let mut progress_events = 0usize;
    loop {
        match events.recv()? {
            OpEvent::Progress { id: ev_id, .. } if ev_id == id => {
                progress_events += 1;
            }
            OpEvent::Finished { id: ev_id, result } if ev_id == id => {
                let elapsed = start.elapsed();
                match result {
                    Finished::Done(outcome) if outcome.completed && outcome.skipped.is_empty() => {
                        return Ok((elapsed, progress_events));
                    }
                    Finished::Done(outcome) => {
                        return Err(format!(
                            "operation incomplete: completed={}, skipped={}",
                            outcome.completed,
                            outcome.skipped.len()
                        )
                        .into());
                    }
                    other => return Err(format!("operation failed: {other:?}").into()),
                }
            }
            OpEvent::Conflict { .. } | OpEvent::Failed { .. } | OpEvent::Password { .. } => {
                return Err("unexpected interactive prompt in benchmark".into());
            }
            _ => {}
        }
    }
}

struct Case<'a> {
    label: &'a str,
    source: &'a Path,
    ext: &'a str,
    format: Format,
    level: Level,
}

fn bench_format(
    ops: &Operations,
    events: &flume::Receiver<OpEvent>,
    work: &Path,
    case: Case<'_>,
) -> Result<(), Box<dyn Error>> {
    let archive = work.join(format!("{}.{}", case.label, case.ext));
    if archive.exists() {
        fs::remove_file(&archive)?;
    }
    let (comp_time, comp_events) = run_op(
        ops,
        events,
        Request::Compress {
            sources: vec![case.source.to_path_buf()],
            archive: archive.clone(),
            format: case.format,
            level: case.level,
        },
    )?;
    let archive_bytes = fs::metadata(&archive)?.len();

    let out_dir = work.join(format!("out-{}", case.label));
    if out_dir.exists() {
        fs::remove_dir_all(&out_dir)?;
    }
    fs::create_dir_all(&out_dir)?;
    let (ext_time, ext_events) = run_op(
        ops,
        events,
        Request::Extract {
            archive: archive.clone(),
            into: out_dir.clone(),
            layout: Layout::Here,
            trash_archive: false,
        },
    )?;
    println!(
        "{:<18} archive={:>7.2} MiB | compress={:>7.1} ms ({:>5} ev) | extract={:>7.1} ms ({:>5} ev)",
        case.label,
        archive_bytes as f64 / (1024.0 * 1024.0),
        comp_time.as_secs_f64() * 1e3,
        comp_events,
        ext_time.as_secs_f64() * 1e3,
        ext_events,
    );
    fs::remove_dir_all(&out_dir)?;
    fs::remove_file(&archive)?;
    Ok(())
}

fn bench_filter_and_focus(listing_dir: &Path) -> Result<(), Box<dyn Error>> {
    if !listing_dir.exists() {
        return Ok(());
    }
    let (mut model, events) = DirectoryModel::new(Arc::new(RealFs))?;
    let generation = model.open(listing_dir);
    let snapshot = loop {
        match events.recv()? {
            ModelEvent::Snapshot(s) if s.generation() == generation && !s.is_loading() => break s,
            ModelEvent::Failed { error, .. } => return Err(error.into()),
            _ => {}
        }
    };

    // NameFilter over all entries
    let plain = NameFilter::new("report").ok_or("plain filter empty")?;
    let glob = NameFilter::new("img_*9*.jpg").ok_or("glob filter empty")?;
    let start = Instant::now();
    let mut plain_hits = 0usize;
    for i in 0..snapshot.len() {
        if plain.matches(snapshot.name(i)) {
            plain_hits += 1;
        }
    }
    let plain_ms = start.elapsed().as_secs_f64() * 1e3;

    let start = Instant::now();
    let mut glob_hits = 0usize;
    for i in 0..snapshot.len() {
        if glob.matches(snapshot.name(i)) {
            glob_hits += 1;
        }
    }
    let glob_ms = start.elapsed().as_secs_f64() * 1e3;

    // Selection focus check: simulate 60 visible rows x 60 frames with focus near bottom
    let mut selection = Selection::default();
    let last_row = snapshot.len().saturating_sub(1);
    selection.select_only(&snapshot, last_row);
    let start = Instant::now();
    let mut focused_count = 0usize;
    for _frame in 0..60 {
        for row in 0..60.min(snapshot.len()) {
            // O(1) focus check matching updated pane.rs.
            if selection.is_focused(&snapshot, row) {
                focused_count += 1;
            }
        }
    }
    let focus_ms = start.elapsed().as_secs_f64() * 1e3;
    println!(
        "filter-{}k-plain   {:>7.1} ms ({plain_hits} hits)",
        snapshot.len() / 1000,
        plain_ms
    );
    println!(
        "filter-{}k-glob    {:>7.1} ms ({glob_hits} hits)",
        snapshot.len() / 1000,
        glob_ms
    );
    println!(
        "focus-{}k-60f      {:>7.1} ms (hits={focused_count})",
        snapshot.len() / 1000,
        focus_ms
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let work: PathBuf = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: bench_archive <work_dir> [listing_500k_dir]")?;
    let listing_dir = std::env::args_os().nth(2).map(PathBuf::from);
    fs::create_dir_all(&work)?;

    let small_tree = work.join("src-small-2000");
    let large_tree = work.join("src-large-32m");
    let single_large = work.join("single_32m.bin");
    let xz_tree = work.join("src-xz-16m");
    let sevenz_tree = work.join("src-7z-500");
    let copy_tree = work.join("src-copy-1000");
    let flat_copy_dir = work.join("src-copy-1000-flat");

    prepare_small_tree(&small_tree, SMALL_FILES, SMALL_DIRS, 2048)?;
    prepare_large_tree(&large_tree, LARGE_FILES, LARGE_FILE_BYTES)?;
    fs::write(&single_large, fill_pattern(99_999, SINGLE_LARGE_BYTES))?;
    prepare_large_tree(&xz_tree, 8, LARGE_FILE_BYTES)?;
    prepare_small_tree(&sevenz_tree, SEVENZ_FILES, 10, 4096)?;
    prepare_small_tree(&copy_tree, COPY_FILES, 20, 4096)?;
    fs::create_dir_all(&flat_copy_dir)?;
    let flat_sources: Vec<PathBuf> = (0..COPY_FILES)
        .map(|i| {
            let p = flat_copy_dir.join(format!("flat_{i:05}.txt"));
            fs::write(&p, fill_pattern(20_000 + i, 4096))?;
            Ok::<_, Box<dyn Error>>(p)
        })
        .collect::<Result<_, _>>()?;

    let (ops, events) = Operations::new(
        Arc::new(RealFs),
        Arc::new(NoTrash),
        Arc::new(NoForeignReader),
    );

    println!("=== bench_archive in {} ===", work.display());
    for case in [
        Case {
            label: "zip-2000-small",
            source: &small_tree,
            ext: "zip",
            format: Format::Zip,
            level: Level::Normal,
        },
        Case {
            label: "zip-16x2m",
            source: &large_tree,
            ext: "zip",
            format: Format::Zip,
            level: Level::Normal,
        },
        Case {
            label: "targz-2000-small",
            source: &small_tree,
            ext: "tar.gz",
            format: Format::TarGz,
            level: Level::Normal,
        },
        Case {
            label: "targz-1x32m",
            source: &single_large,
            ext: "tar.gz",
            format: Format::TarGz,
            level: Level::Normal,
        },
        Case {
            label: "tarzst-16x2m",
            source: &large_tree,
            ext: "tar.zst",
            format: Format::TarZst,
            level: Level::Normal,
        },
        Case {
            label: "tarxz-8x2m",
            source: &xz_tree,
            ext: "tar.xz",
            format: Format::TarXz,
            level: Level::Fast,
        },
        Case {
            label: "7z-500-small",
            source: &sevenz_tree,
            ext: "7z",
            format: Format::SevenZ,
            level: Level::Fast,
        },
    ] {
        bench_format(&ops, &events, &work, case)?;
    }

    let copy_dest = work.join("out-copy-1000");
    if copy_dest.exists() {
        fs::remove_dir_all(&copy_dest)?;
    }
    fs::create_dir_all(&copy_dest)?;
    let (copy_time, copy_ev) = run_op(
        &ops,
        &events,
        Request::Copy {
            sources: vec![copy_tree.clone()],
            into: copy_dest.clone(),
        },
    )?;
    println!(
        "{:<18} {:>20} | copy    ={:>7.1} ms ({:>5} ev)",
        "copy-1000-small",
        "1000 files",
        copy_time.as_secs_f64() * 1e3,
        copy_ev
    );
    fs::remove_dir_all(&copy_dest)?;

    let flat_dest = work.join("out-copy-1000-files");
    if flat_dest.exists() {
        fs::remove_dir_all(&flat_dest)?;
    }
    fs::create_dir_all(&flat_dest)?;
    let (flat_time, flat_ev) = run_op(
        &ops,
        &events,
        Request::Copy {
            sources: flat_sources,
            into: flat_dest.clone(),
        },
    )?;
    println!(
        "{:<18} {:>20} | copy    ={:>7.1} ms ({:>5} ev)",
        "copy-1000-files",
        "1000 files",
        flat_time.as_secs_f64() * 1e3,
        flat_ev
    );
    fs::remove_dir_all(&flat_dest)?;

    let large_copy_dest = work.join("out-copy-16x2m");
    if large_copy_dest.exists() {
        fs::remove_dir_all(&large_copy_dest)?;
    }
    fs::create_dir_all(&large_copy_dest)?;
    let (large_copy_time, large_copy_ev) = run_op(
        &ops,
        &events,
        Request::Copy {
            sources: vec![large_tree.clone()],
            into: large_copy_dest.clone(),
        },
    )?;
    println!(
        "{:<18} {:>20} | copy    ={:>7.1} ms ({:>5} ev)",
        "copy-16x2m",
        "16 x 2 MiB",
        large_copy_time.as_secs_f64() * 1e3,
        large_copy_ev
    );
    fs::remove_dir_all(&large_copy_dest)?;

    let delete_target = work.join("out-delete-1000");
    if delete_target.exists() {
        fs::remove_dir_all(&delete_target)?;
    }
    prepare_small_tree(&delete_target, COPY_FILES, 20, 4096)?;
    let (del_time, del_ev) = run_op(
        &ops,
        &events,
        Request::Delete {
            paths: vec![delete_target.clone()],
        },
    )?;
    println!(
        "{:<18} {:>20} | delete  ={:>7.1} ms ({:>5} ev)",
        "delete-1000-small",
        "1000 files",
        del_time.as_secs_f64() * 1e3,
        del_ev
    );
    if delete_target.exists() {
        fs::remove_dir_all(&delete_target)?;
    }

    if let Some(dir) = listing_dir {
        bench_filter_and_focus(&dir)?;
    }

    fs::remove_dir_all(&work)?;
    Ok(())
}
