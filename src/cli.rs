//! Command line parsing. Hand written: no dependencies, and the help text is the documentation.

use std::path::PathBuf;

use crate::plan::Policy;
use crate::util::parse_size;
use crate::verify::Verify;

pub const USAGE: &str = "\
rustcopy 0.2.1 - copiador y movedor con cola, verificacion y diario reanudable

USO
  rustcopy cp --dest <CARPETA> [ORIGEN...]     copiar
  rustcopy mv --dest <CARPETA> [ORIGEN...]     mover
  rustcopy resume <DIARIO>                     reanudar un trabajo cortado

ORIGENES
  Los origenes se pueden escribir en la linea de comandos, o pasar por stdin con
  --from-list - (separados por NUL), que es lo que usa rustyfiles para selecciones
  grandes: no hay limite de longitud de linea de comandos.

OPCIONES
  --dest <CARPETA>       carpeta destino (obligatoria en cp y mv)
  --from-list <FICHERO>  lee los origenes de FICHERO, o de stdin con -
  --list-sep <nul|nl>    separador de --from-list (por defecto: nul)
  --on-conflict <P>      ask (por defecto), overwrite, skip, keep-both, newer, smaller
  --verify <M>           none (por defecto), quick (tamano y fecha), full (relee y compara)
  --threads <N>          ficheros copiados a la vez (por defecto: hasta 8)
  --limit <TAM>          limite de velocidad global, p. ej. 20M (0 = sin limite)
  --journal-dir <CARPETA> donde se guardan los diarios (por defecto: datos de usuario)
  --no-journal           no escribe diario: un corte no se puede reanudar
  --include-system       copia tambien archivos del sistema (pagefile.sys, $RECYCLE.BIN...).
                         Por defecto se omiten: Windows los tiene abiertos y solo dan errores
  --progress <M>         plain (por defecto), json, none
  --results <FICHERO>    escribe una linea por fichero (ok o fallo) en texto escapado,
                         para que otro programa lea el resultado sin analizar JSON
  --dry-run              ensena el plan y no toca nada
  -q, --quiet            solo errores
  -v, --verbose          una linea por fichero
  -h, --help             esta ayuda
  -V, --version          version

CODIGOS DE SALIDA
  0 todo bien   1 hubo fallos   2 uso incorrecto   3 conflicto sin resolver
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Copy => "cp",
            Mode::Move => "mv",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSep {
    Nul,
    Newline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
    Plain,
    Json,
    None,
}

#[derive(Debug, Clone)]
pub struct Args {
    /// `None` when the user asked for `resume`.
    pub mode: Option<Mode>,
    pub resume: Option<PathBuf>,
    pub sources: Vec<PathBuf>,
    pub dest: Option<PathBuf>,
    pub from_list: Option<String>,
    pub list_sep: ListSep,
    pub policy: Policy,
    pub verify: Verify,
    pub threads: usize,
    pub limit_bps: u64,
    pub journal_dir: Option<PathBuf>,
    pub no_journal: bool,
    pub progress: ProgressMode,
    pub results: Option<PathBuf>,
    pub dry_run: bool,
    /// Copiar también los archivos del sistema (pagefile.sys, $RECYCLE.BIN...). Por defecto no.
    pub include_system: bool,
    pub quiet: bool,
    pub verbose: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            mode: None,
            resume: None,
            sources: Vec::new(),
            dest: None,
            from_list: None,
            list_sep: ListSep::Nul,
            policy: Policy::Ask,
            verify: Verify::None,
            threads: default_threads(),
            limit_bps: 0,
            journal_dir: None,
            no_journal: false,
            progress: ProgressMode::Plain,
            results: None,
            dry_run: false,
            include_system: false,
            quiet: false,
            verbose: false,
        }
    }
}

fn default_threads() -> usize {
    // Many small files go faster side by side; one huge file does not, and the disk decides.
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(4)
}

pub enum Parsed {
    /// Boxed: on Windows `Args` is wide enough that the plain variant would make every
    /// `Parsed` this large, and clippy (rightly) says so.
    Run(Box<Args>),
    Help,
    Version,
}

pub fn parse<I: IntoIterator<Item = String>>(argv: I) -> Result<Parsed, String> {
    let mut it = argv.into_iter().peekable();
    let mut args = Args::default();
    let mut seen_mode = false;

    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "cp" | "copy" if !seen_mode => {
                args.mode = Some(Mode::Copy);
                seen_mode = true;
            }
            "mv" | "move" if !seen_mode => {
                args.mode = Some(Mode::Move);
                seen_mode = true;
            }
            "resume" if !seen_mode => {
                seen_mode = true;
                let p = it.next().ok_or("resume necesita la ruta del diario")?;
                args.resume = Some(PathBuf::from(p));
            }
            "--dest" | "-d" => args.dest = Some(PathBuf::from(take(&mut it, "--dest")?)),
            "--from-list" => args.from_list = Some(take(&mut it, "--from-list")?),
            "--list-sep" => {
                args.list_sep = match take(&mut it, "--list-sep")?.to_ascii_lowercase().as_str() {
                    "nul" => ListSep::Nul,
                    "nl" | "newline" => ListSep::Newline,
                    other => return Err(format!("--list-sep solo acepta nul o nl, no {other:?}")),
                }
            }
            "--on-conflict" => {
                args.policy = Policy::parse(&take(&mut it, "--on-conflict")?)
                    .ok_or_else(|| "--on-conflict: ask, overwrite, skip, keep-both, newer o smaller".to_string())?
            }
            "--verify" => {
                args.verify = match take(&mut it, "--verify")?.to_ascii_lowercase().as_str() {
                    "none" | "off" | "no" => Verify::None,
                    "quick" | "fast" => Verify::Quick,
                    "full" | "hash" | "yes" => Verify::Full,
                    other => return Err(format!("--verify solo acepta none, quick o full, no {other:?}")),
                }
            }
            "--threads" | "-j" => {
                let v = take(&mut it, "--threads")?;
                args.threads = v.parse().map_err(|_| format!("--threads no es un numero: {v:?}"))?;
                if args.threads == 0 {
                    args.threads = 1;
                }
            }
            "--limit" => args.limit_bps = parse_size(&take(&mut it, "--limit")?)?,
            "--journal-dir" => args.journal_dir = Some(PathBuf::from(take(&mut it, "--journal-dir")?)),
            "--no-journal" => args.no_journal = true,
            "--progress" => {
                args.progress = match take(&mut it, "--progress")?.to_ascii_lowercase().as_str() {
                    "plain" => ProgressMode::Plain,
                    "json" => ProgressMode::Json,
                    "none" | "off" => ProgressMode::None,
                    other => return Err(format!("--progress solo acepta plain, json o none, no {other:?}")),
                }
            }
            "--results" => args.results = Some(PathBuf::from(take(&mut it, "--results")?)),
            "--dry-run" | "-n" => args.dry_run = true,
            "--include-system" => args.include_system = true,
            "-q" | "--quiet" => args.quiet = true,
            "-v" | "--verbose" => args.verbose = true,
            other if other.starts_with('-') => return Err(format!("opcion desconocida: {other}")),
            other => {
                if !seen_mode {
                    return Err(format!("esperaba cp, mv o resume antes de {other:?}"));
                }
                args.sources.push(PathBuf::from(other));
            }
        }
    }

    if let Some(j) = &args.resume {
        if !args.sources.is_empty() {
            return Err("resume no admite origenes: se leen del diario".into());
        }
        let _ = j;
        return Ok(Parsed::Run(Box::new(args)));
    }
    if args.mode.is_none() {
        return Err("esperaba cp, mv o resume (prueba --help)".into());
    }
    if args.dest.is_none() {
        return Err("falta --dest <CARPETA>".into());
    }
    if args.sources.is_empty() && args.from_list.is_none() {
        return Err("no hay origenes: pasalos detras de las opciones o usa --from-list -".into());
    }
    Ok(Parsed::Run(Box::new(args)))
}

fn take<I: Iterator<Item = String>>(it: &mut I, flag: &str) -> Result<String, String> {
    it.next().ok_or_else(|| format!("{flag} necesita un valor"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Parsed, String> {
        parse(v.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_a_plain_copy() {
        let Parsed::Run(a) = p(&["cp", "--dest", "D:/out", "a.txt", "b.txt"]).unwrap() else {
            panic!("not run")
        };
        assert_eq!(a.mode, Some(Mode::Copy));
        assert_eq!(a.sources.len(), 2);
        assert_eq!(a.dest.as_ref().unwrap().to_str().unwrap(), "D:/out");
    }

    #[test]
    fn parses_the_rustyfiles_contract() {
        let Parsed::Run(a) = p(&[
            "cp", "--dest", "D:/out", "--from-list", "-", "--on-conflict", "keep-both",
            "--verify", "full", "--progress", "json",
        ])
        .unwrap() else {
            panic!("not run")
        };
        assert_eq!(a.from_list.as_deref(), Some("-"));
        assert_eq!(a.policy, Policy::KeepBoth);
        assert_eq!(a.verify, Verify::Full);
        assert_eq!(a.progress, ProgressMode::Json);
    }

    #[test]
    fn rejects_bad_usage() {
        assert!(p(&["cp", "a.txt"]).is_err(), "sin --dest");
        assert!(p(&["cp", "--dest", "d"]).is_err(), "sin origenes");
        assert!(p(&["a.txt", "--dest", "d"]).is_err(), "sin verbo");
        assert!(p(&["cp", "--dest", "d", "--threads", "x", "a"]).is_err());
        assert!(p(&["cp", "--nope"]).is_err());
    }

    #[test]
    fn resume_takes_a_journal() {
        let Parsed::Run(a) = p(&["resume", "/tmp/x.journal"]).unwrap() else {
            panic!("not run")
        };
        assert!(a.resume.is_some());
    }
}
