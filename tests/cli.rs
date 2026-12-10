//! Tests that drive the real binary the way rustyfiles and a person do: arguments, stdin, exit codes.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_rustycopier");

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("rc-it-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
    fn p(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.p(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str], stdin: Option<Vec<u8>>) -> Out {
    let mut cmd = Command::new(BIN);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn().expect("spawn");
    if let Some(bytes) = stdin {
        child.stdin.as_mut().unwrap().write_all(&bytes).unwrap();
        child.stdin.take();
    }
    let out = child.wait_with_output().expect("wait");
    Out {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Every line of `--progress json` output has to be one JSON object: rustyfiles parses them.
fn json_events(stdout: &str) -> Vec<&str> {
    stdout.lines().filter(|l| !l.trim().is_empty()).collect()
}

fn part_files(dir: &Path) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                n += part_files(&p);
            } else if p.to_string_lossy().contains("rustycopier-part") {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn copies_a_file_and_speaks_json() {
    let s = Scratch::new("json");
    s.write("a.txt", b"hola");
    let out = run(
        &["cp", "--dest", s.p("out").to_str().unwrap(), s.p("a.txt").to_str().unwrap(), "--progress", "json", "--no-journal"],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/a.txt")).unwrap(), b"hola");
    let lines = json_events(&out.stdout);
    assert!(lines.iter().all(|l| l.starts_with('{') && l.ends_with('}')), "{:?}", lines);
    assert!(lines.iter().any(|l| l.contains("\"event\":\"plan\"") && l.contains("\"files\":1")));
    assert!(lines.iter().any(|l| l.contains("\"event\":\"end\"") && l.contains("\"copied\":1")));
    assert_eq!(part_files(&s.p("out")), 0, "no deben quedar ficheros .part");
}

#[test]
fn takes_the_list_of_files_on_stdin() {
    let s = Scratch::new("stdin");
    s.write("uno.txt", b"1");
    s.write("dos.txt", b"22");
    let list = format!(
        "{}\0{}\0",
        s.p("uno.txt").display(),
        s.p("dos.txt").display()
    );
    let out = run(
        &["cp", "--dest", s.p("out").to_str().unwrap(), "--from-list", "-", "--on-conflict", "overwrite"],
        Some(list.into_bytes()),
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/uno.txt")).unwrap(), b"1");
    assert_eq!(std::fs::read(s.p("out/dos.txt")).unwrap(), b"22");
}

#[test]
fn keep_both_numbers_the_second_copy() {
    let s = Scratch::new("both");
    s.write("src/a.txt", b"nuevo");
    s.write("out/a.txt", b"viejo");
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(), s.p("src/a.txt").to_str().unwrap(),
            "--on-conflict", "keep-both", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/a.txt")).unwrap(), b"viejo", "el original no se toca");
    assert_eq!(std::fs::read(s.p("out/a (2).txt")).unwrap(), b"nuevo");
}

#[test]
fn skip_leaves_the_destination_alone() {
    let s = Scratch::new("skip");
    s.write("src/a.txt", b"nuevo");
    s.write("out/a.txt", b"viejo");
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(), s.p("src/a.txt").to_str().unwrap(),
            "--on-conflict", "skip", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/a.txt")).unwrap(), b"viejo");
    assert!(out.stdout.contains("1 omitidos"));
}

#[test]
fn full_verification_copies_identical_bytes() {
    let s = Scratch::new("verify");
    let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    s.write("src/big.bin", &payload);
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(), s.p("src").to_str().unwrap(),
            "--verify", "full", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/src/big.bin")).unwrap(), payload);
}

#[test]
fn a_missing_source_is_an_error_but_the_rest_goes() {
    let s = Scratch::new("missing");
    s.write("ok.txt", b"voy");
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(),
            s.p("ok.txt").to_str().unwrap(), s.p("fantasma.txt").to_str().unwrap(),
            "--on-conflict", "overwrite", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 1, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/ok.txt")).unwrap(), b"voy");
    assert!(out.stderr.contains("fantasma.txt"));
}

#[test]
fn move_takes_the_original_away() {
    let s = Scratch::new("move");
    s.write("src/a.txt", b"mueveme");
    s.write("src/sub/b.txt", b"y a mi");
    let out = run(
        &[
            "mv", "--dest", s.p("out").to_str().unwrap(), s.p("src").to_str().unwrap(),
            "--on-conflict", "overwrite", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(std::fs::read(s.p("out/src/a.txt")).unwrap(), b"mueveme");
    assert!(!s.p("src").exists(), "la carpeta de origen debe desaparecer");
}

#[test]
fn dry_run_touches_nothing() {
    let s = Scratch::new("dry");
    s.write("src/a.txt", b"no me copies");
    let out = run(
        &["cp", "--dest", s.p("out").to_str().unwrap(), s.p("src").to_str().unwrap(), "--dry-run", "--on-conflict", "overwrite"],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("a.txt"), "el plan se imprime");
    assert!(!s.p("out").exists(), "no debe crearse el destino");
}

#[test]
fn resume_finishes_what_a_cut_job_left() {
    let s = Scratch::new("resume");
    for i in 0..3 {
        s.write(&format!("src/f{i}.bin"), &vec![i as u8 + 1; 50_000]);
    }
    let jobs = s.p("jobs");
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(), s.p("src").to_str().unwrap(),
            "--on-conflict", "overwrite", "--journal-dir", jobs.to_str().unwrap(), "--progress", "none",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let journal = std::fs::read_dir(&jobs)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "journal"))
        .expect("el diario existe");

    // A file that disappeared after the run has to be copied again on resume: the journal is a
    // promise, not proof.
    std::fs::remove_file(s.p("out/src/f1.bin")).unwrap();
    let out = run(&["resume", journal.to_str().unwrap(), "--progress", "none"], None);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(s.p("out/src/f1.bin").exists(), "vuelve a aparecer");
    assert_eq!(std::fs::read(s.p("out/src/f2.bin")).unwrap().len(), 50_000);
    // And the journal keeps growing in the same file instead of starting another one.
    let count = std::fs::read_dir(&jobs).unwrap().count();
    assert_eq!(count, 1, "no debe crear un diario nuevo");
}

#[test]
fn bad_usage_exits_2_with_a_hint() {
    let out = run(&["cp", "a.txt"], None);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("--help"));
}

#[test]
fn help_and_version_work() {
    let help = run(&["--help"], None);
    assert_eq!(help.code, 0);
    assert!(help.stdout.contains("rustycopier cp --dest"));
    let version = run(&["--version"], None);
    assert_eq!(version.code, 0);
    assert!(version.stdout.starts_with("rustycopier 0.1.0"));
}

#[test]
fn a_folder_is_never_copied_into_itself() {
    let s = Scratch::new("loop");
    s.write("mine/a.txt", b"a");
    let out = run(
        &[
            "cp", "--dest", s.p("mine").to_str().unwrap(), s.p("mine").to_str().unwrap(),
            "--on-conflict", "overwrite", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stderr.contains("dentro del destino"));
    assert!(!s.p("mine/mine").exists(), "no debe crear copias anidadas");
}

#[test]
fn leaves_a_results_file_the_file_manager_can_read() {
    let s = Scratch::new("results");
    s.write("src/a.txt", b"a");
    s.write("src/b.txt", b"bb");
    let res = s.p("resultados.txt");
    let out = run(
        &[
            "cp", "--dest", s.p("out").to_str().unwrap(), s.p("src").to_str().unwrap(),
            "--on-conflict", "overwrite", "--results", res.to_str().unwrap(),
            "--progress", "none", "--no-journal",
        ],
        None,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let text = std::fs::read_to_string(&res).unwrap();
    let ok_lines: Vec<&str> = text.lines().filter(|l| l.starts_with("ok\t")).collect();
    assert_eq!(ok_lines.len(), 2, "{text}");
    assert!(ok_lines.iter().any(|l| l.contains("a.txt")));
    // Tres campos separados por tabulador, como espera quien lo lee.
    assert!(ok_lines.iter().all(|l| l.split('\t').count() == 3));
}
