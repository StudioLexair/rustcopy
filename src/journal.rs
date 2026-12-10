//! The journal: one line per finished file, written and flushed as it happens.
//!
//! If the machine loses power in the middle of a 300 GB copy, `rustycopier resume` reads this file
//! and carries on where it stopped instead of starting again.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::plan::{self, Pair};

pub const MAGIC: &str = "rustycopier-journal 1";

pub struct Journal {
    path: PathBuf,
    file: File,
    closed: bool,
}

impl Journal {
    /// Writes the header and the whole plan, then the file stays open for `done` marks.
    pub fn create(dir: &Path, mode: &str, dest: &Path, pairs: &[Pair]) -> io::Result<Journal> {
        fs::create_dir_all(dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = dir.join(format!("job-{stamp}.journal"));
        let mut file = OpenOptions::new().create_new(true).write(true).open(&path)?;
        writeln!(file, "{MAGIC}")?;
        writeln!(file, "mode\t{mode}")?;
        writeln!(file, "dest\t{}", crate::util::esc(&dest.to_string_lossy()))?;
        writeln!(file, "started\t{stamp}")?;
        for line in plan::journal_lines(pairs) {
            writeln!(file, "{line}")?;
        }
        file.flush()?;
        Ok(Journal { path, file, closed: false })
    }

    /// Reopens an existing journal to keep writing in it: a job resumed twice is still one job.
    pub fn reopen(path: &Path) -> io::Result<Journal> {
        let file = OpenOptions::new().append(true).open(path)?;
        Ok(Journal { path: path.to_path_buf(), file, closed: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Called once per copied file, from whichever worker copied it.
    pub fn mark(&mut self, index: usize) -> io::Result<()> {
        writeln!(self.file, "done\t{index}")?;
        self.file.flush()
    }

    /// A finished job keeps its file: `resume` on it then finds nothing left to do.
    pub fn finish(&mut self, copied: usize, failed: usize) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }
        writeln!(self.file, "end\t{copied}\t{failed}")?;
        self.file.flush()?;
        self.closed = true;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub mode: String,
    pub dest: PathBuf,
    pub pairs: Vec<Pair>,
    pub done: Vec<usize>,
    pub finished: bool,
}

pub fn load(path: &Path) -> io::Result<Loaded> {
    let file = File::open(path)?;
    let mut lines = BufReader::new(file).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    if first != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} no parece un diario de rustycopier", path.display()),
        ));
    }
    let mut mode = String::from("cp");
    let mut dest = PathBuf::new();
    let mut pairs: Vec<Pair> = Vec::new();
    let mut done = Vec::new();
    let mut finished = false;

    for line in lines {
        let line = line?;
        let mut parts = line.split('\t');
        match parts.next().unwrap_or("") {
            "mode" => mode = parts.next().unwrap_or("cp").to_string(),
            "dest" => dest = PathBuf::from(crate::util::unesc(parts.next().unwrap_or(""))),
            "plan" => {
                let size = parts.next().unwrap_or("0").parse().unwrap_or(0);
                let src = PathBuf::from(crate::util::unesc(parts.next().unwrap_or("")));
                let dst = PathBuf::from(crate::util::unesc(parts.next().unwrap_or("")));
                pairs.push(Pair { src, dst, size });
            }
            "done" => {
                if let Some(i) = parts.next().and_then(|s| s.parse::<usize>().ok()) {
                    done.push(i);
                }
            }
            "end" => finished = true,
            _ => {}
        }
    }
    Ok(Loaded { mode, dest, pairs, done, finished })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_round_trips_and_remembers_what_is_done() {
        let dir = std::env::temp_dir().join(format!("rc-journal-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let pairs = vec![
            Pair { src: "C:\\a\tb.txt".into(), dst: "D:\\out\\a.txt".into(), size: 10 },
            Pair { src: "C:\\two.txt".into(), dst: "D:\\out\\two.txt".into(), size: 20 },
        ];
        let mut j = Journal::create(&dir, "cp", Path::new("D:\\out"), &pairs).unwrap();
        j.mark(0).unwrap();
        j.finish(1, 0).unwrap();
        let loaded = load(j.path()).unwrap();
        assert_eq!(loaded.mode, "cp");
        assert_eq!(loaded.dest, PathBuf::from("D:\\out"));
        assert_eq!(loaded.done, vec![0]);
        assert!(loaded.finished);
        assert_eq!(loaded.pairs.len(), 2);
        assert_eq!(loaded.pairs[0].src, PathBuf::from("C:\\a\tb.txt"));
        assert_eq!(loaded.pairs[1].size, 20);
        fs::remove_dir_all(&dir).ok();
    }
}
