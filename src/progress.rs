//! Output: a live line for a person, or event lines for a program (rustyfiles reads these).

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::cli::ProgressMode;
use crate::feed::{End, Feed, FileRow, Phase, Status};
use crate::util::{fmt_dur, human, json};

pub struct Reporter {
    mode: ProgressMode,
    quiet: bool,
    verbose: bool,
    total: u64,
    started: Instant,
    done: AtomicU64,
    /// When the window is the one watching: every event goes here instead of the screen.
    feed: Option<Arc<Feed>>,
}

impl Reporter {
    pub fn new(mode: ProgressMode, quiet: bool, verbose: bool, total: u64) -> Self {
        Self {
            mode,
            quiet,
            verbose,
            total,
            started: Instant::now(),
            done: AtomicU64::new(0),
            feed: None,
        }
    }

    /// A reporter that writes into the window's shared state instead of the terminal.
    pub fn with_feed(feed: Arc<Feed>, total: u64) -> Self {
        Self {
            mode: ProgressMode::None,
            quiet: true,
            verbose: false,
            total,
            started: Instant::now(),
            done: AtomicU64::new(0),
            feed: Some(feed
            ),
        }
    }

    pub fn add_bytes(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
        if let Some(f) = &self.feed {
            f.add_bytes(n);
        }
    }

    /// Which file a worker picked up, for the window's live line.
    pub fn begin_file(&self, worker: usize, src: &Path) {
        if let Some(f) = &self.feed {
            f.begin_file(worker, src);
        }
    }

    pub fn end_file(&self, worker: usize) {
        if let Some(f) = &self.feed {
            f.end_file(worker);
        }
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    pub fn is_json(&self) -> bool {
        self.mode == ProgressMode::Json
    }

    /// The starting picture, before any byte moves.
    pub fn plan(&self, files: usize, bytes: u64, skipped: usize, missing: usize, dirs: usize, verify: &str) {
        if let Some(f) = &self.feed {
            f.plan(files, bytes, dirs);
            f.set_phase(Phase::Working);
            f.set_message(verify.to_string());
            return;
        }
        if self.is_json() {
            println!(
                "{{\"event\":\"plan\",\"files\":{files},\"bytes\":{bytes},\"dirs\":{dirs},\"skipped\":{skipped},\"missing\":{missing},\"verify\":\"{verify}\"}}"
            );
            let _ = std::io::stdout().flush();
        } else if !self.quiet {
            eprintln!(
                "plan: {files} ficheros, {}, {dirs} carpetas, verificacion {}{}",
                human(bytes),
                verify,
                if skipped > 0 { format!(", {skipped} omitidos por conflicto") } else { String::new() }
            );
        }
    }

    /// One file finished, skipped or failed.
    pub fn file(&self, src: &Path, dst: &Path, status: &str, detail: Option<&str>) {
        if let Some(f) = &self.feed {
            // Cada archivo que termina cuenta, sea cual sea su final: asi "3 / 40" baja
            // mientras se copia y no solo al acabar.
            f.finished_files.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let st = match status {
                "ok" => Status::Ok,
                "skip" => Status::Skipped,
                _ => Status::Failed,
            };
            f.push_row(FileRow {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                status: st,
                detail: detail.map(|d| d.to_string()),
            });
            return;
        }
        if self.is_json() {
            let err = match detail {
                Some(d) => format!(",\"error\":\"{}\"", json(d)),
                None => String::new(),
            };
            println!(
                "{{\"event\":\"file\",\"status\":\"{status}\",\"src\":\"{}\",\"dst\":\"{}\"{err}}}",
                json(&src.to_string_lossy()),
                json(&dst.to_string_lossy())
            );
            let _ = std::io::stdout().flush();
            return;
        }
        if self.verbose && !self.quiet {
            match status {
                "ok" => eprintln!("  ok   {} -> {}", src.display(), dst.display()),
                "skip" => eprintln!("  omit {}", src.display()),
                _ => eprintln!(
                    "  FALLO {}: {}",
                    src.display(),
                    detail.unwrap_or("error desconocido")
                ),
            }
        }
    }

    /// The line that rewrites itself while the copy runs.
    pub fn tick(&self) {
        if self.feed.is_some() || self.mode != ProgressMode::Plain || self.quiet {
            return;
        }
        let done = self.done();
        let pct = if self.total > 0 { (done as f64 / self.total as f64) * 100.0 } else { 0.0 };
        let secs = self.started.elapsed().as_secs_f64().max(0.001);
        let speed = done as f64 / secs;
        let eta = if speed > 1.0 { (self.total.saturating_sub(done)) as f64 / speed } else { f64::NAN };
        eprint!(
            "\r  {:3.0}%  {}/{}  {}/s  queda {}      ",
            pct,
            human(done),
            human(self.total),
            human(speed as u64),
            fmt_dur(eta)
        );
        let _ = std::io::stderr().flush();
    }

    pub fn clear_line(&self) {
        if self.feed.is_none() && self.mode == ProgressMode::Plain && !self.quiet {
            eprint!("\r{:80}\r", "");
            let _ = std::io::stderr().flush();
        }
    }

    /// The last word: counts, time and where the journal is.
    pub fn end(&self, copied: usize, failed: usize, skipped: usize, journal: Option<&Path>) {
        let secs = self.started.elapsed().as_secs_f64();
        if let Some(f) = &self.feed {
            let cancelled = f.cancel.load(std::sync::atomic::Ordering::Relaxed);
            f.finish(End {
                copied,
                failed,
                skipped,
                bytes: f.done_bytes(),
                seconds: secs,
                cancelled,
            });
            return;
        }
        let bytes = self.done();
        if self.is_json() {
            let j = match journal {
                Some(p) => format!(",\"journal\":\"{}\"", json(&p.to_string_lossy())),
                None => String::new(),
            };
            println!(
                "{{\"event\":\"end\",\"copied\":{copied},\"failed\":{failed},\"skipped\":{skipped},\"bytes\":{bytes},\"seconds\":{secs:.3}{j}}}"
            );
            let _ = std::io::stdout().flush();
            return;
        }
        if self.quiet {
            return;
        }
        println!(
            "listo: {copied} copiados, {failed} fallidos, {skipped} omitidos, {} en {}",
            human(bytes),
            fmt_dur(secs)
        );
        if let Some(p) = journal {
            println!("diario: {}", p.display());
        }
    }
}
