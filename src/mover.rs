use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Rule;

/// Cek apakah `path` berada di dalam (atau sama dengan) `ancestor`.
/// Dipakai untuk mencegah infinite loop kalau dest_dir ada di dalam watch_dir.
pub fn is_inside(path: &Path, ancestor: &Path) -> bool {
    let a = match std::fs::canonicalize(ancestor) {
        Ok(p) => p,
        Err(_) => ancestor.to_path_buf(),
    };
    let p = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(_) => path.to_path_buf(),
    };
    // Bandingkan juga parent kalau path adalah file
    let check = if p.is_file() {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone())
    } else {
        p.clone()
    };
    check.starts_with(&a) || p == a
}

/// Cek apakah file cocok dengan rule (ekstensi atau pattern).
pub fn matches_rule(path: &Path, rule: &Rule) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name_os) = path.file_name() else {
        return false;
    };
    let name = name_os.to_string_lossy().to_lowercase();

    // Cek ekstensi (case-insensitive, tanpa titik)
    if !rule.extensions.is_empty() {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext_lower = ext.to_lowercase();
            if rule
                .extensions
                .iter()
                .any(|e| e.trim_start_matches('.').to_lowercase() == ext_lower)
            {
                return true;
            }
        }
    }

    // Cek pattern glob
    for pat in &rule.patterns {
        if let Ok(p) = glob::Pattern::new(&pat.to_lowercase()) {
            if p.matches(&name) {
                return true;
            }
        }
    }

    false
}

/// Tunggu file selesai ditulis. Pulling ukuran & coba buka exclusive sampai stabil.
pub fn wait_until_stable(path: &Path, settle_ms: u64) -> Result<()> {
    let settle = Duration::from_millis(settle_ms.max(200));
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut last_size: i64 = -1;
    let mut last_change = Instant::now();

    loop {
        if !path.exists() {
            anyhow::bail!("File hilang saat menunggu stabil: {path:?}");
        }
        let size = fs::metadata(path).map(|m| m.len() as i64).unwrap_or(-1);
        if size != last_size {
            last_size = size;
            last_change = Instant::now();
        } else if last_change.elapsed() >= settle {
            // Coba buka write untuk memastikan tidak ter-lock (Windows)
            if fs::OpenOptions::new().read(true).write(true).open(path).is_ok() {
                return Ok(());
            }
        }
        if Instant::now() > deadline {
            anyhow::bail!("Timeout menunggu file stabil: {path:?}");
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Resolve nama unik kalau tujuan sudah ada (file.png → file (1).png)
pub fn unique_destination(dest_dir: &Path, file_name: &str) -> PathBuf {
    let initial = dest_dir.join(file_name);
    if !initial.exists() {
        return initial;
    }
    let stem;
    let ext;
    let p = Path::new(file_name);
    stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    let mut i = 1;
    loop {
        let candidate = dest_dir.join(format!("{stem} ({i}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
        i += 1;
    }
}

/// Move file ke destination, handle conflict & cross-drive.
pub fn move_file(src: &Path, dest_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dest_dir)
        .with_context(|| format!("Gagal bikin folder tujuan {dest_dir:?}"))?;

    let file_name = src
        .file_name()
        .context("Source tidak punya nama file")?
        .to_string_lossy()
        .to_string();
    let final_dest = unique_destination(dest_dir, &file_name);

    // Coba rename dulu (cepat kalau 1 volume)
    match fs::rename(src, &final_dest) {
        Ok(()) => Ok(final_dest),
        Err(_) => {
            // Fallback: copy + delete (cross-volume)
            fs::copy(src, &final_dest)
                .with_context(|| format!("Copy gagal {src:?} -> {final_dest:?}"))?;
            fs::remove_file(src).with_context(|| format!("Hapus asal gagal {src:?}"))?;
            Ok(final_dest)
        }
    }
}
