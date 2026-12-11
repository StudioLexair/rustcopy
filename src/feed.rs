//! What the window reads while a copy runs. The engine writes, the interface reads once a frame.
//!
//! Everything here is atomics or a mutex held for a few instructions: the interface thread never
//! waits on a disk, which is the whole point of the engine running on its own threads.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Ok,
    Failed,
    Skipped,
}

#[derive(Clone, Debug)]
pub struct FileRow {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub status: Status,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle,
    Planning,
    Working,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct End {
    pub copied: usize,
    pub failed: usize,
    pub skipped: usize,
    pub bytes: u64,
    pub seconds: f64,
    pub cancelled: bool,
}

pub struct Feed {
    pub phase: Mutex<Phase>,
    pub message: Mutex<String>,
    pub done_bytes: AtomicU64,
    pub total_bytes: AtomicU64,
    pub planned_files: AtomicUsize,
    pub planned_dirs: AtomicUsize,
    pub finished_files: AtomicUsize,
    pub failed_files: AtomicUsize,
    pub skipped_files: AtomicUsize,
    /// Shared with the engine's `Options`, so the window's buttons reach the workers.
    pub cancel: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub started: Mutex<Option<Instant>>,
    pub end: Mutex<Option<End>>,
    pub rows: Mutex<Vec<FileRow>>,
    /// `(worker, file being copied)` so the window can show what is moving right now.
    pub current: Mutex<Vec<(usize, PathBuf)>>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            phase: Mutex::new(Phase::Idle),
            message: Mutex::new(String::new()),
            done_bytes: AtomicU64::new(0),
            total_bytes: AtomicU64::new(0),
            planned_files: AtomicUsize::new(0),
            planned_dirs: AtomicUsize::new(0),
            finished_files: AtomicUsize::new(0),
            failed_files: AtomicUsize::new(0),
            skipped_files: AtomicUsize::new(0),
            cancel: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            started: Mutex::new(None),
            end: Mutex::new(None),
            rows: Mutex::new(Vec::new()),
            current: Mutex::new(Vec::new()),
        }
    }
}

impl Feed {
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh run: clears the last one but keeps the same shared handle.
    pub fn reset(&self) {
        *lock(&self.phase) = Phase::Planning;
        lock(&self.message).clear();
        self.done_bytes.store(0, Ordering::Relaxed);
        self.total_bytes.store(0, Ordering::Relaxed);
        self.planned_files.store(0, Ordering::Relaxed);
        self.planned_dirs.store(0, Ordering::Relaxed);
        self.finished_files.store(0, Ordering::Relaxed);
        self.failed_files.store(0, Ordering::Relaxed);
        self.skipped_files.store(0, Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
        *lock(&self.started) = Some(Instant::now());
        *lock(&self.end) = None;
        lock(&self.rows).clear();
        lock(&self.current).clear();
    }

    pub fn set_phase(&self, p: Phase) {
        *lock(&self.phase) = p;
    }

    pub fn phase(&self) -> Phase {
        *lock(&self.phase)
    }

    pub fn set_message(&self, m: impl Into<String>) {
        *lock(&self.message) = m.into();
    }

    pub fn message(&self) -> String {
        lock(&self.message).clone()
    }

    pub fn plan(&self, files: usize, bytes: u64, dirs: usize) {
        self.planned_files.store(files, Ordering::Relaxed);
        self.total_bytes.store(bytes, Ordering::Relaxed);
        self.planned_dirs.store(dirs, Ordering::Relaxed);
    }

    pub fn add_bytes(&self, n: u64) {
        self.done_bytes.fetch_add(n, Ordering::Relaxed);
    }

    pub fn done_bytes(&self) -> u64 {
        self.done_bytes.load(Ordering::Relaxed)
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_bytes.load(Ordering::Relaxed)
    }

    pub fn push_row(&self, row: FileRow) {
        let mut rows = lock(&self.rows);
        // The window shows the newest first, and never grows without limit.
        rows.insert(0, row);
        if rows.len() > 400 {
            rows.truncate(400);
        }
    }

    pub fn begin_file(&self, worker: usize, path: &std::path::Path) {
        let mut cur = lock(&self.current);
        if let Some(slot) = cur.iter_mut().find(|(w, _)| *w == worker) {
            slot.1 = path.to_path_buf();
        } else {
            cur.push((worker, path.to_path_buf()));
        }
    }

    pub fn end_file(&self, worker: usize) {
        lock(&self.current).retain(|(w, _)| *w != worker);
    }

    pub fn finish(&self, end: End) {
        self.finished_files
            .store(end.copied + end.skipped + end.failed, Ordering::Relaxed);
        self.failed_files.store(end.failed, Ordering::Relaxed);
        self.skipped_files.store(end.skipped, Ordering::Relaxed);
        *lock(&self.phase) = if end.failed > 0 { Phase::Failed } else { Phase::Done };
        *lock(&self.end) = Some(end);
    }

    pub fn end(&self) -> Option<End> {
        lock(&self.end).clone()
    }

    pub fn elapsed(&self) -> f64 {
        lock(&self.started)
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0)
    }

    /// Bytes per second so far; 0 until something has moved.
    pub fn speed(&self) -> f64 {
        // Freeze the final average when the job ends; otherwise the denominator keeps
        // growing while the completed window remains open and the displayed rate falls.
        if let Some(end) = self.end() {
            if end.seconds < 0.05 {
                return 0.0;
            }
            return end.bytes as f64 / end.seconds;
        }
        let secs = self.elapsed();
        if secs < 0.05 {
            return 0.0;
        }
        self.done_bytes() as f64 / secs
    }

    pub fn eta(&self) -> Option<f64> {
        let speed = self.speed();
        if speed < 1.0 {
            return None;
        }
        Some((self.total_bytes().saturating_sub(self.done_bytes())) as f64 / speed)
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total_bytes();
        if total == 0 {
            return 0.0;
        }
        (self.done_bytes() as f64 / total as f64).clamp(0.0, 1.0) as f32
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase(), Phase::Planning | Phase::Working)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_and_estimates_stay_sane() {
        let f = Feed::new();
        assert_eq!(f.fraction(), 0.0);
        f.reset();
        f.plan(2, 1000, 0);
        f.add_bytes(500);
        assert!((f.fraction() - 0.5).abs() < 0.01);
        assert!(f.is_running());
        f.finish(End { copied: 2, failed: 0, skipped: 0, bytes: 1000, seconds: 1.0, cancelled: false });
        assert_eq!(f.phase(), Phase::Done);
        assert_eq!(f.end().unwrap().copied, 2);
        assert_eq!(f.speed(), 1000.0);
    }

    #[test]
    fn rows_never_grow_without_a_limit() {
        let f = Feed::new();
        for i in 0..450 {
            f.push_row(FileRow {
                src: PathBuf::from(format!("a{i}")),
                dst: PathBuf::from(format!("b{i}")),
                status: Status::Ok,
                detail: None,
            });
        }
        assert_eq!(lock(&f.rows).len(), 400);
    }
}
