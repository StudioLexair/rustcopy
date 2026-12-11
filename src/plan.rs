//! The plan: which files, from where to where, and what to do when the destination is taken.
//!
//! Conflicts are settled here, before a byte moves, so the copy itself never stops to ask. That is
//! also what makes `--dry-run` honest: it shows exactly the work the real run would do.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use crate::util::{esc, unique_path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Ask,
    Overwrite,
    Skip,
    KeepBoth,
    /// Copy only when the source is newer than what is already there.
    Newer,
    /// Copy only when the file at the destination is smaller (a broken earlier copy).
    Smaller,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        Some(match s.to_ascii_lowercase().as_str() {
            "ask" => Policy::Ask,
            "overwrite" | "replace" => Policy::Overwrite,
            "skip" => Policy::Skip,
            "keep-both" | "keep" | "both" => Policy::KeepBoth,
            "newer" => Policy::Newer,
            "smaller" => Policy::Smaller,
            _ => return None,
        })
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Overwrite,
    Skip,
    KeepBoth,
}

/// Asked once per conflict. `None` means the user gave up: the whole job stops.
pub trait Asker {
    fn ask(&mut self, src: &Path, dst: &Path) -> Option<Act>;
}

/// Reads answers from the console, and remembers "do this for all of them".
pub struct ConsoleAsker {
    sticky: Option<Act>,
    console: Option<Box<dyn BufRead>>,
}

impl ConsoleAsker {
    pub fn new() -> Self {
        let console: Option<Box<dyn BufRead>> = open_console().map(|f| Box::new(BufReader::new(f)) as Box<dyn BufRead>);
        Self { sticky: None, console }
    }

    pub fn is_interactive(&self) -> bool {
        self.console.is_some()
    }

    fn read_line(&mut self) -> Option<String> {
        let mut line = String::new();
        let c = self.console.as_mut()?;
        match c.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim().to_string()),
        }
    }
}

impl Default for ConsoleAsker {
    fn default() -> Self {
        Self::new()
    }
}

impl Asker for ConsoleAsker {
    fn ask(&mut self, src: &Path, dst: &Path) -> Option<Act> {
        if let Some(a) = self.sticky {
            return Some(a);
        }
        // Sin consola no se puede preguntar: quien llama ya habrá elegido una politica fija.
        self.console.as_ref()?;
        eprintln!(
            "\nconflicto: ya existe\n  {}\ny el original\n  {}\n  [r] reemplazar  [o] omitir  [a] conservar ambos  [R] reemplazar todo  [O] omitir todo  [x] cancelar",
            dst.display(),
            src.display()
        );
        loop {
            eprint!("  > ");
            let _ = std::io::stderr().flush();
            let answer = self.read_line()?;
            match answer.as_str() {
                "r" | "R" => {
                    if answer == "R" {
                        self.sticky = Some(Act::Overwrite);
                    }
                    return Some(Act::Overwrite);
                }
                "o" | "O" | "s" | "S" => {
                    if answer != "o" {
                        self.sticky = Some(Act::Skip);
                    }
                    return Some(Act::Skip);
                }
                "a" | "k" | "K" => return Some(Act::KeepBoth),
                "x" | "q" | "" => return None,
                _ => eprintln!("  no entendido: r, o, a, R, O o x"),
            }
        }
    }
}

#[cfg(unix)]
fn open_console() -> Option<fs::File> {
    fs::File::open("/dev/tty").ok()
}

#[cfg(windows)]
fn open_console() -> Option<fs::File> {
    fs::File::open("CONIN$").ok()
}

#[cfg(not(any(unix, windows)))]
fn open_console() -> Option<fs::File> {
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        fs::File::open("CONIN$").ok()
    } else {
        None
    }
}

/// One file to copy. `size` is the source size at plan time, used for the progress total.
#[derive(Debug, Clone)]
pub struct Pair {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Job {
    pub pairs: Vec<Pair>,
    pub dirs: Vec<PathBuf>,
    /// Folders on the source side, so a move can remove the ones it emptied.
    pub src_dirs: Vec<PathBuf>,
    /// Sources that were not there when the plan was made.
    pub missing: Vec<PathBuf>,
    /// Files left alone because of the conflict policy.
    pub skipped: usize,
    pub total: u64,
    /// Things the user should know: a source inside the destination, a special file, and so on.
    pub notes: Vec<String>,
}

impl Job {
}

/// Settles one conflict. `Ok(None)` means "leave this one alone" (the caller counts it as skipped).
fn decide(
    policy: Policy,
    sticky: &mut Option<Act>,
    asker: &mut dyn Asker,
    src: &Path,
    dst: &Path,
) -> Result<Option<Act>, String> {
    let act = match policy {
        Policy::Overwrite => Some(Act::Overwrite),
        Policy::Skip => Some(Act::Skip),
        Policy::KeepBoth => Some(Act::KeepBoth),
        Policy::Newer => {
            let newer = match (fs::metadata(src), fs::metadata(dst)) {
                (Ok(a), Ok(b)) => match (a.modified().ok(), b.modified().ok()) {
                    (Some(s), Some(d)) => s > d,
                    _ => true,
                },
                _ => true,
            };
            Some(if newer { Act::Overwrite } else { Act::Skip })
        }
        Policy::Smaller => {
            let smaller = match (fs::metadata(src), fs::metadata(dst)) {
                (Ok(a), Ok(b)) => b.len() < a.len(),
                _ => true,
            };
            Some(if smaller { Act::Overwrite } else { Act::Skip })
        }
        Policy::Ask => match sticky {
            Some(a) => Some(*a),
            None => match asker.ask(src, dst) {
                Some(a) => Some(a),
                None => return Err("cancelado en un conflicto".into()),
            },
        },
    };
    Ok(act)
}

/// Walks the sources and turns them into a plan. Nothing is written here.
/// Nombres que Windows no deja copiar (o que no tienen sentido copiar): estan en uso por el
/// sistema, o son papelera y puntos de restauracion. Se detectan por nombre, sin tocar el disco.
pub fn is_system_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    if n.starts_with('$') {
        // $RECYCLE.BIN, $WinREAgent, $Windows.~BT, $MFT...
        return true;
    }
    matches!(
        n.as_str(),
        "pagefile.sys"
            | "hiberfil.sys"
            | "swapfile.sys"
            | "system volume information"
            | "config.msi"
            | "recycler"
    ) || n.starts_with("dumpstack")
}

pub fn build(sources: &[PathBuf], dest: &Path, policy: Policy, asker: &mut dyn Asker) -> Result<Job, String> {
    build_with(sources, dest, policy, asker, false)
}

/// Igual que [`build`], pero deja elegir si se copian los archivos del sistema. Por defecto no:
/// copiar `C:\` a pelo incluiria `pagefile.sys` (20 GB que Windows tiene abiertos) y el usuario
/// acabaria viendo "terminado con fallos" sin haber hecho nada mal.
pub fn build_with(
    sources: &[PathBuf],
    dest: &Path,
    policy: Policy,
    asker: &mut dyn Asker,
    include_system: bool,
) -> Result<Job, String> {
    let mut job = Job::default();
    let mut sticky: Option<Act> = None;
    let dest_abs = absolute(dest);

    for src in sources {
        if fs::metadata(src).is_err() {
            job.missing.push(src.clone());
            continue;
        }
        let name = match src.file_name() {
            Some(n) => n.to_os_string(),
            None => {
                job.notes.push(format!("origen sin nombre, se omite: {}", src.display()));
                continue;
            }
        };
        let dest_root = dest.join(&name);

        // Copying a folder into itself would walk forever: say so instead of filling the disk.
        let src_abs = absolute(src);
        if dest_abs.starts_with(&src_abs) {
            job.notes.push(format!(
                "se omite {}: esta dentro del destino",
                src.display()
            ));
            continue;
        }
        if src_abs == absolute(&dest_root) {
            job.notes.push(format!("se omite {}: es el mismo fichero", src.display()));
            continue;
        }

        let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src.clone(), dest_root)];

        while let Some((s, d)) = stack.pop() {
            let m = match fs::metadata(&s) {
                Ok(m) => m,
                Err(e) => {
                    job.notes.push(format!("no se pudo leer {}: {e}", s.display()));
                    continue;
                }
            };

            if m.is_dir() {
                // A file sitting where a folder has to go.
                if let Ok(dm) = fs::symlink_metadata(&d) {
                    if !dm.is_dir() {
                        match decide(policy, &mut sticky, asker, &s, &d) {
                            Ok(Some(Act::Overwrite)) => {
                                if let Err(e) = fs::remove_file(&d) {
                                    job.notes.push(format!("no se pudo quitar {}: {e}", d.display()));
                                    continue;
                                }
                            }
                            Ok(Some(Act::KeepBoth)) => {
                                let alt = unique_path(&d);
                                job.notes.push(format!("{} -> {}", d.display(), alt.display()));
                                stack.push((s.clone(), alt));
                                continue;
                            }
                            Ok(_) => {
                                job.skipped += 1;
                                continue;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                job.dirs.push(d.clone());
                job.src_dirs.push(s.clone());
                let mut entries: Vec<_> = match fs::read_dir(&s) {
                    Ok(rd) => rd.filter_map(|e| e.ok()).collect(),
                    Err(e) => {
                        job.notes.push(format!("no se pudo listar {}: {e}", s.display()));
                        continue;
                    }
                };
                // Sorted, so two runs of --dry-run print the same thing.
                entries.sort_by_key(|e| e.file_name());
                for entry in entries {
                    let name = entry.file_name();
                    if !include_system && is_system_name(&name.to_string_lossy()) {
                        job.skipped += 1;
                        job.notes.push(format!(
                            "archivo del sistema, se omite: {}",
                            entry.path().display()
                        ));
                        continue;
                    }
                    stack.push((entry.path(), d.join(name)));
                }
            } else if m.is_file() {
                let mut target = d.clone();
                if fs::symlink_metadata(&target).is_ok() {
                    match decide(policy, &mut sticky, asker, &s, &target) {
                        Ok(Some(Act::Overwrite)) => {
                            if let Ok(dm) = fs::symlink_metadata(&target) {
                                if dm.is_dir() && fs::remove_dir_all(&target).is_err() {
                                    job.notes.push(format!("no se pudo quitar la carpeta {}", target.display()));
                                    continue;
                                }
                            }
                        }
                        Ok(Some(Act::KeepBoth)) => target = unique_path(&target),
                        Ok(_) => {
                            job.skipped += 1;
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                }
                job.total = job.total.saturating_add(m.len());
                job.pairs.push(Pair { src: s, dst: target, size: m.len() });
            } else {
                job.notes.push(format!("no es un fichero ni una carpeta, se omite: {}", s.display()));
            }
        }
    }

    Ok(job)
}

/// Makes a path absolute without touching the disk (no canonicalize: the folder may not exist yet).
pub fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        return clean(p);
    }
    match std::env::current_dir() {
        Ok(cwd) => clean(&cwd.join(p)),
        Err(_) => p.to_path_buf(),
    }
}

/// Resolves `.` and `..` textually.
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

/// The plan as journal lines, so a cut job can be rebuilt exactly.
pub fn journal_lines(pairs: &[Pair]) -> Vec<String> {
    pairs
        .iter()
        .map(|p| {
            format!(
                "plan\t{}\t{}\t{}",
                p.size,
                esc(&p.src.to_string_lossy()),
                esc(&p.dst.to_string_lossy())
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Always(Act);
    impl Asker for Always {
        fn ask(&mut self, _: &Path, _: &Path) -> Option<Act> {
            Some(self.0)
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rc-plan-{}-{}", tag, std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn one_file_maps_to_its_name_in_the_destination() {
        let d = scratch("file");
        let src = d.join("a.txt");
        std::fs::write(&src, b"hello").unwrap();
        let dest = d.join("out");
        let mut asker = Always(Act::Overwrite);
        let job = build(std::slice::from_ref(&src), &dest, Policy::Overwrite, &mut asker).unwrap();
        assert_eq!(job.pairs.len(), 1);
        assert_eq!(job.pairs[0].dst, dest.join("a.txt"));
        assert_eq!(job.total, 5);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_tree_keeps_its_shape_and_empty_folders() {
        let d = scratch("tree");
        let src = d.join("src");
        std::fs::create_dir_all(src.join("sub/empty")).unwrap();
        std::fs::write(src.join("sub/b.txt"), b"12").unwrap();
        let dest = d.join("out");
        let mut asker = Always(Act::Overwrite);
        let job = build(&[src], &dest, Policy::Overwrite, &mut asker).unwrap();
        assert_eq!(job.pairs.len(), 1);
        assert_eq!(job.pairs[0].dst, dest.join("src/sub/b.txt"));
        assert!(job.dirs.iter().any(|p| p.ends_with("src/sub/empty")));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn system_names_are_recognised() {
        for name in [
            "pagefile.sys",
            "PAGEFILE.SYS",
            "hiberfil.sys",
            "swapfile.sys",
            "DumpStack.log.tmp",
            "$RECYCLE.BIN",
            "$WinREAgent",
            "System Volume Information",
        ] {
            assert!(is_system_name(name), "{name} deberia ser del sistema");
        }
        for name in ["fotos", "IMG_0001.jpg", "notas.txt", "proyecto.rs"] {
            assert!(!is_system_name(name), "{name} no es del sistema");
        }
    }

    #[test]
    fn system_files_inside_a_tree_are_left_alone() {
        let d = scratch("sysfiles");
        let src = d.join("src");
        let dst = d.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("bueno.txt"), b"hola").unwrap();
        std::fs::write(src.join("pagefile.sys"), b"x".repeat(4096)).unwrap();
        std::fs::create_dir_all(src.join("$RECYCLE.BIN")).unwrap();
        std::fs::write(src.join("$RECYCLE.BIN").join("viejo.bin"), b"x").unwrap();

        let mut asker = Always(Act::Overwrite);
        let job = build(std::slice::from_ref(&src), &dst, Policy::Ask, &mut asker).unwrap();
        assert_eq!(job.pairs.len(), 1, "solo el bueno: {:?}", job.pairs.iter().map(|p| &p.dst).collect::<Vec<_>>());
        assert_eq!(job.total, 4);
        assert_eq!(job.skipped, 2, "pagefile.sys y $RECYCLE.BIN se omiten");

        // Con --include-system si se copian.
        let mut asker = Always(Act::Overwrite);
        let job = build_with(&[src], &dst, Policy::Ask, &mut asker, true).unwrap();
        assert_eq!(job.pairs.len(), 3);
    }

    #[test]
    fn skip_does_not_plan_the_file() {
        let d = scratch("skip");
        let src = d.join("a.txt");
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(dest.join("a.txt"), b"old").unwrap();
        let mut asker = Always(Act::Overwrite);
        let job = build(&[src], &dest, Policy::Skip, &mut asker).unwrap();
        assert!(job.pairs.is_empty());
        assert_eq!(job.skipped, 1);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn keep_both_gives_the_second_copy_a_number() {
        let d = scratch("both");
        let src = d.join("a.txt");
        let dest = d.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(dest.join("a.txt"), b"old").unwrap();
        let mut asker = Always(Act::Overwrite);
        let job = build(&[src], &dest, Policy::KeepBoth, &mut asker).unwrap();
        assert_eq!(job.pairs[0].dst.file_name().unwrap(), "a (2).txt");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_folder_copied_into_itself_is_refused() {
        let d = scratch("loop");
        let src = d.join("mine");
        std::fs::create_dir_all(&src).unwrap();
        let mut asker = Always(Act::Overwrite);
        let job = build(std::slice::from_ref(&src), &src, Policy::Overwrite, &mut asker).unwrap();
        assert!(job.pairs.is_empty());
        assert!(job.notes.iter().any(|n| n.contains("dentro del destino")));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn missing_sources_are_reported_not_fatal() {
        let d = scratch("missing");
        let mut asker = Always(Act::Overwrite);
        let job = build(&[d.join("nope.txt")], &d.join("out"), Policy::Overwrite, &mut asker).unwrap();
        assert_eq!(job.missing.len(), 1);
        std::fs::remove_dir_all(&d).ok();
    }
}
