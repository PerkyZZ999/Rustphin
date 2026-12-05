//! Benchmarks platform hot paths: IconTheme load & lookups, MimeDb matching,
//! thumbnail generation, folder sizing (`TreeWalker`) and foreign archive
//! extraction (`ForeignArchives`).
//!
//! Usage: `bench_platform <work_dir>`

use std::{
    error::Error,
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use rustphin_core::{
    FolderWalker, RealFs,
    archive::{Format, Level},
    ops::{Finished, Layout, NoTrash, OpEvent, Operations, Request},
};
use rustphin_platform::{
    archive_tool::ForeignArchives,
    icons,
    mime::MimeDb,
    thumbnails::{ThumbSize, ThumbnailCache},
    tree_size::TreeWalker,
    xdg,
};

fn bench_icons_and_mime() {
    let data_dirs = xdg::data_dirs();
    let theme_name = xdg::config_home()
        .and_then(|config| icons::system_theme_name(&config))
        .unwrap_or_else(|| "breeze".to_owned());

    let start = Instant::now();
    let theme = icons::IconTheme::load(&theme_name, &data_dirs);
    let load_ms = start.elapsed().as_secs_f64() * 1e3;

    let mimes = MimeDb::load(&data_dirs);
    let samples = [
        "report.pdf",
        "photo.jpg",
        "clip.mp4",
        "archive.tar.zst",
        "notes.md",
        "main.rs",
        "style.css",
        "app.py",
        "data.json",
        "music.flac",
        "sheet.xlsx",
        "slides.pptx",
        "doc.odt",
        "image.webp",
        "vector.svg",
        "script.sh",
        "library.so",
        "font.ttf",
        "mystery.xyzunknown",
        "Makefile",
    ];

    let start = Instant::now();
    let mut found = 0usize;
    for name in samples {
        let mime = mimes.mime_type(name.as_bytes(), false);
        if theme.find(&mimes.icon_names(mime), 16).is_some() {
            found += 1;
        }
        if theme.find(&mimes.icon_names(mime), 64).is_some() {
            found += 1;
        }
    }
    let lookup_ms = start.elapsed().as_secs_f64() * 1e3;

    let start = Instant::now();
    let mut mime_hits = 0usize;
    for _ in 0..5_000 {
        for name in samples {
            if !mimes.mime_type(name.as_bytes(), false).is_empty() {
                mime_hits += 1;
            }
        }
    }
    let mime_ms = start.elapsed().as_secs_f64() * 1e3;

    println!(
        "icon-theme-load    {:>7.1} ms (theme={theme_name})",
        load_ms
    );
    println!(
        "icon-40-lookups    {:>7.1} ms (found={found}/40)",
        lookup_ms
    );
    println!("mime-100k-lookups  {:>7.1} ms (hits={mime_hits})", mime_ms);
}

fn bench_thumbnails(work: &Path) -> Result<(), Box<dyn Error>> {
    let img_dir = work.join("thumb-src");
    let cache_dir = work.join("thumb-cache");
    fs::create_dir_all(&img_dir)?;
    fs::create_dir_all(&cache_dir)?;

    let mut paths = Vec::new();
    for i in 0..24u8 {
        let path = img_dir.join(format!("img_{i:02}.png"));
        let file = fs::File::create(&path)?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), 640, 480);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let mut pixels = vec![0u8; 640 * 480 * 3];
        for (idx, chunk) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            chunk[0] = ((idx + usize::from(i) * 17) & 0xff) as u8;
            chunk[1] = (((idx >> 4) + usize::from(i) * 31) & 0xff) as u8;
            chunk[2] = (((idx >> 8) + usize::from(i) * 53) & 0xff) as u8;
        }
        writer.write_image_data(&pixels)?;
        paths.push(path);
    }

    let cache = ThumbnailCache::new(cache_dir);
    let start = Instant::now();
    let mut ok = 0usize;
    for path in &paths {
        if cache.get(path, ThumbSize::Large).is_some() {
            ok += 1;
        }
    }
    let gen_ms = start.elapsed().as_secs_f64() * 1e3;

    let start = Instant::now();
    let mut hit = 0usize;
    for path in &paths {
        if cache.get(path, ThumbSize::Large).is_some() {
            hit += 1;
        }
    }
    let hit_ms = start.elapsed().as_secs_f64() * 1e3;

    println!("thumbs-24-gen      {:>7.1} ms (ok={ok}/24)", gen_ms);
    println!("thumbs-24-hit      {:>7.1} ms (hit={hit}/24)", hit_ms);
    Ok(())
}

fn bench_tree_size_and_foreign(work: &Path) -> Result<(), Box<dyn Error>> {
    let tree = work.join("tree-5000");
    fs::create_dir_all(&tree)?;
    for d in 0..50 {
        fs::create_dir_all(tree.join(format!("d_{d:02}")))?;
    }
    for i in 0..5_000 {
        fs::write(
            tree.join(format!("d_{:02}/f_{i:05}.dat", i % 50)),
            b"rustphin tree size sample payload bytes 0123456789\n",
        )?;
    }

    let walker = TreeWalker::for_properties();
    let start = Instant::now();
    let given = std::sync::atomic::AtomicBool::new(false);
    let mut final_total = None;
    walker.count(
        &|| {
            if !given.swap(true, std::sync::atomic::Ordering::Relaxed) {
                Some((0, tree.clone()))
            } else {
                None
            }
        },
        &|| false,
        &mut |batch| {
            for &(_, count) in batch {
                if let rustphin_core::FolderCount::Counted(t) = count {
                    final_total = Some(t);
                }
            }
        },
    );
    let walk_ms = start.elapsed().as_secs_f64() * 1e3;
    println!(
        "tree-size-5000     {:>7.1} ms (items={}, bytes={})",
        walk_ms,
        final_total.map_or(0, |t| t.items),
        final_total.map_or(0, |t| t.bytes)
    );

    let tar_path = work.join("sample.tar.gz");
    let (ops, events) = Operations::new(
        Arc::new(RealFs),
        Arc::new(NoTrash),
        Arc::new(ForeignArchives::installed()),
    );
    let id = ops.start(Request::Compress {
        sources: vec![tree.clone()],
        archive: tar_path.clone(),
        format: Format::TarGz,
        level: Level::Fast,
    });
    loop {
        if let OpEvent::Finished { id: ev_id, result } = events.recv()?
            && ev_id == id
        {
            match result {
                Finished::Done(o) if o.completed => break,
                other => return Err(format!("compress failed: {other:?}").into()),
            }
        }
    }
    // Rename to .tgz-foreign so `archive::detect` returns None and routes through ForeignArchives (libarchive)!
    let foreign_path = work.join("sample.pax");
    fs::rename(&tar_path, &foreign_path)?;
    let out_dir = work.join("out-foreign");
    fs::create_dir_all(&out_dir)?;
    let start = Instant::now();
    let id = ops.start(Request::Extract {
        archive: foreign_path,
        into: out_dir,
        layout: Layout::Here,
        trash_archive: false,
    });
    loop {
        if let OpEvent::Finished { id: ev_id, result } = events.recv()?
            && ev_id == id
        {
            match result {
                Finished::Done(o) if o.completed => break,
                other => return Err(format!("foreign extract failed: {other:?}").into()),
            }
        }
    }
    let foreign_ms = start.elapsed().as_secs_f64() * 1e3;
    println!("foreign-5000-ext   {:>7.1} ms (libarchive)", foreign_ms);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let work: PathBuf = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: bench_platform <work_dir>")?;
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    println!("=== bench_platform in {} ===", work.display());
    bench_icons_and_mime();
    bench_thumbnails(&work)?;
    bench_tree_size_and_foreign(&work)?;
    fs::remove_dir_all(&work)?;
    Ok(())
}
