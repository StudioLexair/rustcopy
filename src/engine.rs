//! The copy itself: N workers, one queue, a speed limit, optional verification, and a journal mark
//! per finished file.
//!
//! Files are written to a hidden `.<name>.rustcopy-part` next to the destination and renamed only
//! when they are complete and verified, so a crash never leaves a half file looking like a whole one.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::journal::Journal;
use crate::plan::{Job, Pair};
use crate::results::Results;
use crate::progress::Reporter;
use crate::util::part_path;
use crate::verify::Verify;

const CHUNK: usize = 1 << 20;

pub struct Options {
    pub threads: usize,
    pub verify: Verify,
    pub limit_bps: u64,
    pub move_mode: bool,
    /// Set from the window's Cancel button (or a signal handler): the next chunk stops the copy.
    pub cancel: std::sync::Arc<AtomicBool>,
    /// While set, workers sleep between chunks and the copy holds still.
    pub paused: std::sync::Arc<AtomicBool>,
}

impl Options {
    pub fn new(threads: usize, verify: Verify, limit_bps: u64, move_mode: bool) -> Self {
        Self {
            threads,
            verify,
            limit_bps,
            move_mode,
            cancel: std::sync::Arc::new(AtomicBool::new(false)),
            paused: std::sync::Arc::new(AtomicBool::new(false)),
        }
    }
}

/// How a worker says "the user asked us to stop", which is not a failure to report.
const CANCELLED: &str = "\u{0}cancelled";

#[derive(Debug, Default)]
pub struct Outcome {
    pub copied: usize,
    pub failed: usize,
    pub skipped: usize,
    /// Pairs a previous run of the same journal had already finished.
    pub already: usize,
    pub cancelled: bool,
    pub errors: Vec<(PathBuf, String)>,
}


/// Token bucket shared by every worker: `--limit 20M` means 20M/s in total, not per thread.
struct Limiter {
    bps: u64,
    state: Mutex<(f64, Instant)>,
}

impl Limiter {
    fn new(bps: u64) -> Self {
        Self { bps, state: Mutex::new((bps as f64, Instant::now())) }
    }

    fn acquire(&self, n: u64) {
        if self.bps == 0 {
            return;
        }
        let need = n as f64;
        loop {
            let wait = {
                let mut st = self.state.lock().unwrap();
                let now = Instant::now();
                let dt = now.duration_since(st.1).as_secs_f64();
                st.1 = now;
                st.0 = (st.0 + dt * self.bps as f64).min(self.bps as f64 * 2.0);
                if st.0 >= need {
                    st.0 -= need;
                    return;
                }
                (need - st.0) / self.bps as f64
            };
            thread::sleep(Duration::from_secs_f64(wait.clamp(0.001, 0.25)));
        }
    }
}

struct Shared<'a> {
    job: &'a Job,
    opts: &'a Options,
    rep: &'a Reporter,
    limiter: Limiter,
    journal: &'a Mutex<Option<Journal>>,
    results: &'a Mutex<Option<Results>>,
    next: AtomicUsize,
    copied: AtomicUsize,
    failed: AtomicUsize,
    blocked: AtomicUsize,
    errors: Mutex<Vec<(PathBuf, String)>>,
    done: HashSet<usize>,
}

/// ¿El error es "otro proceso lo tiene abierto" o "no hay permiso"? Windows devuelve 32 y 5.
fn is_locked(msg: &str) -> bool {
    msg.contains("os error 32") || msg.contains("os error 5 ")
        || msg.contains("os error 5)")
        || msg.contains("being used by another process")
        || msg.contains("utilizado por otro proceso")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn run(
    job: &Job,
    opts: &Options,
    rep: &Reporter,
    journal: &Mutex<Option<Journal>>,
    results: &Mutex<Option<Results>>,
    already_done: HashSet<usize>,
) -> Outcome {
    // Empty folders first: they are part of the copy too.
    for d in &job.dirs {
        if let Err(e) = fs::create_dir_all(d) {
            let msg = format!("no se pudo crear {}: {e}", d.display());
            rep.file(d, d, "fail", Some(&msg));
            return Outcome { failed: 1, errors: vec![(d.clone(), msg)], ..Default::default() };
        }
    }

    let already = already_done.len();
    for i in &already_done {
        if let Some(p) = job.pairs.get(*i) {
            rep.add_bytes(p.size);
        }
    }

    let shared = Shared {
        job,
        opts,
        rep,
        limiter: Limiter::new(opts.limit_bps),
        journal,
        results,
        next: AtomicUsize::new(0),
        copied: AtomicUsize::new(0),
        failed: AtomicUsize::new(0),
        blocked: AtomicUsize::new(0),
        errors: Mutex::new(Vec::new()),
        done: already_done,
    };

    let running = AtomicBool::new(true);

    thread::scope(|s| {
        let ticker = s.spawn(|| {
            while running.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(200));
                shared.rep.tick();
            }
        });

        let workers = opts.threads.max(1).min(job.pairs.len().max(1));
        let shared_ref = &shared;
        for id in 0..workers {
            s.spawn(move || worker(shared_ref, id));
        }

        // The ticker exits when `running` goes false; the workers are joined by the scope.
        running.store(false, Ordering::Relaxed);
        let _ = ticker.join();
    });

    shared.rep.clear_line();
    let errors = lock(&shared.errors).clone();
    Outcome {
        copied: shared.copied.load(Ordering::Relaxed),
        failed: shared.failed.load(Ordering::Relaxed),
        skipped: job.skipped + shared.blocked.load(Ordering::Relaxed),
        already,
        cancelled: opts.cancel.load(Ordering::Relaxed),
        errors,
    }
}

fn worker(sh: &Shared<'_>, id: usize) {
    loop {
        if sh.opts.cancel.load(Ordering::Relaxed) {
            return;
        }
        let i = sh.next.fetch_add(1, Ordering::Relaxed);
        if i >= sh.job.pairs.len() {
            return;
        }
        if sh.done.contains(&i) {
            continue;
        }
        let pair = &sh.job.pairs[i];
        sh.rep.begin_file(id, &pair.src);
        let result = copy_one(pair, sh);
        sh.rep.end_file(id);
        match result {
            Ok(()) => {
                sh.copied.fetch_add(1, Ordering::Relaxed);
                sh.rep.file(&pair.src, &pair.dst, "ok", None);
                if let Some(r) = lock(sh.results).as_mut() {
                    if let Err(e) = r.ok(&pair.src, &pair.dst) {
                        eprintln!("aviso: no se pudo anotar el resultado: {e}");
                    }
                }
                if let Some(j) = lock(sh.journal).as_mut() {
                    if let Err(e) = j.mark(i) {
                        // A journal that cannot be written is worth a warning, not a failure:
                        // the copy is still correct, only `resume` gets weaker.
                        eprintln!("aviso: no se pudo anotar en el diario: {e}");
                    }
                }
            }
            Err(e) if e == CANCELLED => return,
            Err(e) => {
                // En uso o sin permiso (os error 32 y 5) no es un fallo del programa: es un
                // archivo que otro tiene abierto. Se cuenta como omitido y se dice por que.
                if is_locked(&e) {
                    sh.blocked.fetch_add(1, Ordering::Relaxed);
                    sh.rep.file(&pair.src, &pair.dst, "skip", Some(&e));
                } else {
                    sh.failed.fetch_add(1, Ordering::Relaxed);
                    sh.rep.file(&pair.src, &pair.dst, "fail", Some(&e));
                    lock(&sh.errors).push((pair.src.clone(), e.clone()));
                }
                if let Some(r) = lock(sh.results).as_mut() {
                    let _ = r.fail(&pair.src, &e);
                }
            }
        }
    }
}

fn copy_one(p: &Pair, sh: &Shared<'_>) -> Result<(), String> {
    if let Some(parent) = p.dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
    }

    // A move on the same volume is a rename: instant, no bytes, nothing to verify.
    if sh.opts.move_mode && !p.dst.exists() && fs::rename(&p.src, &p.dst).is_ok() {
        sh.rep.add_bytes(p.size);
        return Ok(());
    }

    let part = part_path(&p.dst);
    let src_meta = fs::metadata(&p.src).map_err(|e| format!("no se pudo leer el original: {e}"))?;
    let mut reader = File::open(&p.src).map_err(|e| format!("no se pudo abrir el original: {e}"))?;
    let written = {
        let mut writer = File::create(&part).map_err(|e| format!("no se pudo escribir {}: {e}", part.display()))?;
        let mut buf = vec![0u8; CHUNK];
        let mut written: u64 = 0;
        loop {
            if sh.opts.cancel.load(Ordering::Relaxed) {
                drop(writer);
                let _ = fs::remove_file(&part);
                return Err(CANCELLED.to_string());
            }
            while sh.opts.paused.load(Ordering::Relaxed) {
                if sh.opts.cancel.load(Ordering::Relaxed) {
                    drop(writer);
                    let _ = fs::remove_file(&part);
                    return Err(CANCELLED.to_string());
                }
                thread::sleep(Duration::from_millis(60));
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let _ = fs::remove_file(&part);
                    return Err(format!("error leyendo el original: {e}"));
                }
            };
            sh.limiter.acquire(n as u64);
            if let Err(e) = writer.write_all(&buf[..n]) {
                let _ = fs::remove_file(&part);
                return Err(format!("error escribiendo: {e}"));
            }
            written += n as u64;
            sh.rep.add_bytes(n as u64);
        }
        if let Err(e) = writer.flush() {
            let _ = fs::remove_file(&part);
            return Err(format!("error vaciando el bufer: {e}"));
        }
        // Keep the date of the original, so "newer" and Explorer's columns still make sense.
        if let Ok(m) = src_meta.modified() {
            let _ = writer.set_modified(m);
        }
        written
    };

    let _ = fs::set_permissions(&part, src_meta.permissions());

    if written != src_meta.len() {
        let _ = fs::remove_file(&part);
        return Err(format!("se escribieron {written} de {} bytes", src_meta.len()));
    }

    match sh.opts.verify {
        Verify::None => {}
        Verify::Quick => {
            let part_meta = fs::metadata(&part).map_err(|e| format!("no se pudo releer lo copiado: {e}"))?;
            if part_meta.len() != src_meta.len() {
                let _ = fs::remove_file(&part);
                return Err(format!("tamano distinto tras copiar: {} y {}", part_meta.len(), src_meta.len()));
            }
        }
        Verify::Full => {
            if let Err(e) = verify_full(&p.src, &part) {
                let _ = fs::remove_file(&part);
                return Err(e);
            }
        }
    }

    if let Err(e) = fs::rename(&part, &p.dst) {
        let _ = fs::remove_file(&part);
        return Err(format!("no se pudo dejar en su sitio: {e}"));
    }

    if sh.opts.move_mode {
        if let Err(e) = fs::remove_file(&p.src) {
            return Err(format!("copiado, pero no se pudo borrar el original: {e}"));
        }
    }
    Ok(())
}

/// Reads both files back and compares them chunk by chunk.
fn verify_full(src: &Path, dst: &Path) -> Result<(), String> {
    let mut a = File::open(src).map_err(|e| format!("verificacion: no se pudo abrir el original: {e}"))?;
    let mut b = File::open(dst).map_err(|e| format!("verificacion: no se pudo abrir lo copiado: {e}"))?;
    let mut ba = vec![0u8; CHUNK];
    let mut bb = vec![0u8; CHUNK];
    let mut offset: u64 = 0;
    loop {
        let na = read_full(&mut a, &mut ba)?;
        let nb = read_full(&mut b, &mut bb)?;
        if na != nb {
            return Err(format!("verificacion: distinto tamano a partir del byte {offset}"));
        }
        if na == 0 {
            return Ok(());
        }
        if ba[..na] != bb[..nb] {
            let at = ba[..na].iter().zip(&bb[..nb]).position(|(x, y)| x != y).unwrap_or(0);
            return Err(format!(
                "verificacion: el byte {} no coincide con el original",
                offset + at as u64
            ));
        }
        offset += na as u64;
    }
}

fn read_full(f: &mut File, buf: &mut [u8]) -> Result<usize, String> {
    let mut filled = 0;
    while filled < buf.len() {
        match f.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("verificacion: error de lectura: {e}")),
        }
    }
    Ok(filled)
}

/// After a move, the source folders that are now empty are removed, deepest first.
pub fn tidy_sources(job: &Job) {
    let mut dirs = job.src_dirs.clone();
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for d in dirs {
        let _ = fs::remove_dir(&d);
    }
}

