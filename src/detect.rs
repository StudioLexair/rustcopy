//! Finding the other program this engine is made for.
//!
//! rustyfiles can hand its copies to an external program (see the patch in
//! `docs/INTEGRACION-rustyfiles.md`). When it is installed, the window says so and offers the path
//! to paste into its settings. Nothing is written to its files from here.

use std::path::{Path, PathBuf};

/// Where rustyfiles usually ends up on Windows, newest installer first.
const PLACES: [&str; 6] = [
    r"Programs\rustyfiles\rustyfiles.exe",
    r"rustyfiles\rustyfiles.exe",
    r"..\Local\Programs\rustyfiles\rustyfiles.exe",
    r"Microsoft\WinGet\Links\rustyfiles.exe",
    r"Programs\rustyfiles\rustyfiles app.exe",
    r"rustyfiles\rustyfiles app.exe",
];

pub fn rustyfiles() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("RUSTYFILES_EXE") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["LOCALAPPDATA", "APPDATA", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Ok(v) = std::env::var(var) {
            if !v.is_empty() {
                roots.push(PathBuf::from(v));
            }
        }
    }

    for root in &roots {
        for tail in PLACES {
            let p = root.join(tail);
            if p.is_file() {
                return Some(clean(&p));
            }
        }
    }

    // A scoop or portable install puts it on PATH.
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["rustyfiles.exe", "rustyfiles"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// A readable path, without the `\..\Local\...` that the places list leaves behind.
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// True when this process was started by rustyfiles through the environment variable, which is how
/// the prototype integration in the docs switches engines.
pub fn started_by_rustyfiles() -> bool {
    std::env::var_os("RUSTYFILES_COPIER").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_resolves_the_dot_dot_in_the_places_list() {
        let sep = if cfg!(windows) { "\\" } else { "/" };
        let raw = format!("a{sep}Local{sep}..{sep}Local{sep}Programs{sep}x.exe");
        assert_eq!(
            clean(Path::new(&raw)),
            PathBuf::from(format!("a{sep}Local{sep}Programs{sep}x.exe"))
        );
    }

    #[test]
    fn detection_never_panics_without_the_program() {
        let found = rustyfiles();
        if let Some(p) = found {
            assert!(p.is_file());
        }
    }
}
