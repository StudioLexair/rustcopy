//! `--results <FICHERO>`: what happened to every file, in a form another program can read
//! without a JSON parser and without worrying about backslashes inside paths.
//!
//! One line per file, tab separated, every field escaped with `crate::util::esc`:
//!
//! ```text
//! ok<TAB><source><TAB><destination>
//! fail<TAB><source><TAB><what went wrong>
//! ```
//!
//! rustyfiles reads this after the run to build its undo records.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::util::esc;

pub struct Results {
    file: File,
}

impl Results {
    pub fn open(path: &Path) -> io::Result<Results> {
        let file = OpenOptions::new().create(true).truncate(true).write(true).open(path)?;
        Ok(Results { file })
    }

    pub fn ok(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        writeln!(
            self.file,
            "ok\t{}\t{}",
            esc(&src.to_string_lossy()),
            esc(&dst.to_string_lossy())
        )?;
        self.file.flush()
    }

    pub fn fail(&mut self, src: &Path, why: &str) -> io::Result<()> {
        writeln!(self.file, "fail\t{}\t{}", esc(&src.to_string_lossy()), esc(why))?;
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_per_file_with_escaped_paths() {
        let dir = std::env::temp_dir().join(format!("rc-results-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.txt");
        let mut r = Results::open(&path).unwrap();
        r.ok(Path::new("C:\\a\tb.txt"), Path::new("D:\\out\\a.txt")).unwrap();
        r.fail(Path::new("C:\\malo.txt"), "sin permisos").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let first = text.lines().next().unwrap();
        assert!(first.starts_with("ok\t"), "{first}");
        assert!(first.contains("C:\\\\a\\tb.txt"), "{first}");
        assert!(text.lines().nth(1).unwrap().starts_with("fail\tC:\\\\malo.txt\t"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
