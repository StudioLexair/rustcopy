//! rustycopier: a copy and move engine with a queue, verification and a resumable journal.
//!
//! Built to be driven by a file manager (rustyfiles calls it with `--from-list -` and
//! `--progress json`) and to be pleasant by hand.

mod cli;
mod engine;
mod journal;
mod plan;
mod progress;
mod results;
mod util;
mod verify;

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;

use cli::{Args, ListSep, Mode, Parsed, ProgressMode};
use engine::Options;
use plan::{ConsoleAsker, Job, Policy};
use progress::Reporter;

fn main() {
    std::process::exit(real_main());
}

fn real_main() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(argv) {
        Ok(Parsed::Help) => {
            print!("{}", cli::USAGE);
            0
        }
        Ok(Parsed::Version) => {
            println!("rustycopier {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Ok(Parsed::Run(args)) => run(*args),
        Err(e) => {
            eprintln!("rustycopier: {e}");
            eprintln!("prueba: rustycopier --help");
            2
        }
    }
}

fn run(mut args: Args) -> i32 {
    let quiet_or_json = args.quiet || args.progress == ProgressMode::Json;

    // ---- the plan (or the journal we are resuming) -------------------------------------------
    let (job, already_done, dest_for_journal, mode) = match &args.resume {
        Some(path) => match journal::load(path) {
            Ok(loaded) => {
                if loaded.finished {
                    eprintln!("rustycopier: {} ya estaba terminado", path.display());
                }
                let total: u64 = loaded.pairs.iter().map(|p| p.size).sum();
                let job = Job {
                    total,
                    pairs: loaded.pairs,
                    skipped: 0,
                    ..Default::default()
                };
                let done: HashSet<usize> = loaded.done.into_iter().collect();
                let mode = if loaded.mode == "mv" { Mode::Move } else { Mode::Copy };
                (job, done, loaded.dest, mode)
            }
            Err(e) => {
                eprintln!("rustycopier: no se pudo leer el diario {}: {e}", path.display());
                return 2;
            }
        },
        None => {
            let sources = match collect_sources(&args) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("rustycopier: {e}");
                    return 2;
                }
            };
            if sources.is_empty() {
                eprintln!("rustycopier: no hay origenes");
                return 2;
            }
            let dest = args.dest.clone().unwrap_or_default();
            // --dry-run keeps its promise: no folder is created either.
            if !args.dry_run {
                if let Err(e) = std::fs::create_dir_all(&dest) {
                    eprintln!("rustycopier: no se pudo preparar el destino {}: {e}", dest.display());
                    return 1;
                }
            }
            let mut asker = ConsoleAsker::new();
            let can_ask = asker.is_interactive();
            let was_ask = args.policy == Policy::Ask;
            if was_ask && !can_ask {
                args.policy = Policy::Skip;
            }
            match plan::build(&sources, &dest, args.policy, &mut asker) {
                Ok(job) => {
                    if was_ask && !can_ask && job.skipped > 0 {
                        eprintln!(
                            "aviso: no hay consola para preguntar; {} conflictos omitidos (usa --on-conflict)",
                            job.skipped
                        );
                    }
                    (job, HashSet::new(), dest, args.mode.unwrap_or(Mode::Copy))
                }
                Err(e) => {
                    eprintln!("rustycopier: {e}");
                    return 3;
                }
            }
        }
    };

    // A journal is a promise, not proof: a file deleted since then is copied again.
    let already_done: HashSet<usize> = already_done
        .into_iter()
        .filter(|i| {
            job.pairs
                .get(*i)
                .and_then(|p| std::fs::metadata(&p.dst).ok().map(|m| m.len() == p.size))
                .unwrap_or(false)
        })
        .collect();

    for note in &job.notes {
        eprintln!("nota: {note}");
    }
    for miss in &job.missing {
        eprintln!("falta: {}", miss.display());
    }

    if args.dry_run {
        return dry_run(&job, &args, mode);
    }

    // ---- the journal -------------------------------------------------------------------------
    let journal_dir = args.journal_dir.clone().unwrap_or_else(|| util::data_dir().join("jobs"));
    let journal = if args.no_journal {
        None
    } else {
        let made = match (&args.resume, mode) {
            (Some(path), _) => journal::Journal::reopen(path),
            (None, m) => journal::Journal::create(&journal_dir, m.word(), &dest_for_journal, &job.pairs),
        };
        match made {
            Ok(j) => Some(j),
            Err(e) => {
                eprintln!("rustycopier: no se pudo escribir el diario: {e} (seguimos, pero sin reanudar)");
                None
            }
        }
    };
    let journal_path = journal.as_ref().map(|j| j.path().to_path_buf());
    let journal = Mutex::new(journal);

    let results = match &args.results {
        Some(path) => match results::Results::open(path) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("rustycopier: no se pudo abrir {}: {e}", path.display());
                return 2;
            }
        },
        None => None,
    };
    let results = Mutex::new(results);

    // ---- the copy ----------------------------------------------------------------------------
    let reporter = Reporter::new(args.progress, quiet_or_json && args.progress != ProgressMode::Json, args.verbose, job.total);
    reporter.plan(
        job.pairs.len(),
        job.total,
        job.skipped,
        job.missing.len(),
        job.dirs.len(),
        args.verify.word(),
    );

    let opts = Options {
        threads: args.threads,
        verify: args.verify,
        limit_bps: args.limit_bps,
        move_mode: mode == Mode::Move,
    };

    let outcome = engine::run(&job, &opts, &reporter, &journal, &results, already_done);

    if opts.move_mode {
        engine::tidy_sources(&job);
    }

    if let Some(j) = journal.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = j.finish(outcome.copied, outcome.failed);
    }

    if !args.quiet && !reporter.is_json() && !job.missing.is_empty() {
        eprintln!("  {} origenes no existian y no se tocaron", job.missing.len());
    }
    reporter.end(outcome.copied, outcome.failed, outcome.skipped, journal_path.as_deref());

    if !args.quiet && !reporter.is_json() {
        if outcome.already > 0 {
            eprintln!("  ({} ya estaban copiados de una vez anterior)", outcome.already);
        }
        for (path, err) in &outcome.errors {
            eprintln!("  fallo: {}: {err}", path.display());
        }
    }

    if outcome.failed > 0 || !job.missing.is_empty() {
        1
    } else {
        0
    }
}

fn dry_run(job: &Job, args: &Args, mode: Mode) -> i32 {
    let dest_count = job.pairs.len();
    if args.quiet {
        return 0;
    }
    if args.progress == ProgressMode::Json {
        for p in &job.pairs {
            println!(
                "{{\"event\":\"plan-file\",\"src\":\"{}\",\"dst\":\"{}\",\"bytes\":{}}}",
                util::json(&p.src.to_string_lossy()),
                util::json(&p.dst.to_string_lossy()),
                p.size
            );
        }
        println!(
            "{{\"event\":\"dry-run\",\"files\":{dest_count},\"dirs\":{},\"bytes\":{},\"skipped\":{},\"mode\":\"{}\"}}",
            job.dirs.len(),
            job.total,
            job.skipped,
            mode.word()
        );
        return 0;
    }
    println!(
        "se {}ian {} ficheros ({}) y {} carpetas en total; {} omitidos por conflicto",
        if mode == Mode::Move { "mover" } else { "copiar" },
        dest_count,
        util::human(job.total),
        job.dirs.len(),
        job.skipped
    );
    for p in &job.pairs {
        println!("  {} -> {}", p.src.display(), p.dst.display());
    }
    if !job.missing.is_empty() {
        return 1;
    }
    0
}

fn collect_sources(args: &Args) -> Result<Vec<PathBuf>, String> {
    let mut out = args.sources.clone();
    if let Some(list) = &args.from_list {
        let text = if list == "-" {
            let mut s = String::new();
            std::io::stdin()
                .read_to_string(&mut s)
                .map_err(|e| format!("no se pudo leer la lista de stdin: {e}"))?;
            s
        } else {
            std::fs::read_to_string(list).map_err(|e| format!("no se pudo leer {list}: {e}"))?
        };
        let sep = match args.list_sep {
            ListSep::Nul => '\0',
            ListSep::Newline => '\n',
        };
        for part in text.split(sep) {
            let part = part.trim_end_matches('\r');
            if !part.is_empty() {
                out.push(PathBuf::from(part));
            }
        }
    }
    Ok(out)
}
