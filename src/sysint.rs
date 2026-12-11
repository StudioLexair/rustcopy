//! Instalación en Windows: menú contextual, accesos directos y entrada en "Aplicaciones".
//!
//! Todo se escribe en `HKCU` (el usuario actual), así que **no hace falta ser administrador** ni
//! sale la ventana de UAC. Se usan `reg.exe` y PowerShell, que están en cualquier Windows, para no
//! arrastrar dependencias nuevas al programa.
//!
//! La "cola" que hay entre «Copiar con RustCopy» y «Pegar con RustCopy» es un fichero de texto en
//! `%LOCALAPPDATA%\rustcopy\queue.txt`. No se toca el portapapeles del sistema: así el pegado de
//! RustCopy no se mezcla con el de Explorer y sobrevive a un reinicio del programa.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::i18n::{Key, Lang};

/// Dónde se instala: `%LOCALAPPDATA%\Programs\RustCopy`, la carpeta correcta para programas de
/// un solo usuario (no requiere permisos y no ensucia `Program Files`).
pub fn install_dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(p) => PathBuf::from(p).join("Programs").join("RustCopy"),
        None => crate::util::data_dir().join("app"),
    }
}

pub fn installed_exe() -> PathBuf {
    install_dir().join(exe_name())
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "RustCopy.exe"
    } else {
        "rustcopy-gui"
    }
}

pub fn is_installed() -> bool {
    installed_exe().is_file()
}

// ---------------------------------------------------------------- cola de copiado

fn queue_path() -> PathBuf {
    crate::util::data_dir().join("queue.txt")
}

/// Añade rutas a la cola. Si la cola es vieja (más de dos segundos sin tocarse) se empieza de cero:
/// eso distingue una selección nueva de las cinco llamadas seguidas que hace Explorer cuando
/// seleccionas cinco archivos.
pub fn queue_append(paths: &[PathBuf]) -> std::io::Result<()> {
    use std::io::Write;
    let q = queue_path();
    if let Some(dir) = q.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let fresh = match std::fs::metadata(&q).and_then(|m| m.modified()) {
        Ok(t) => t.elapsed().map(|d| d.as_secs_f64() > 2.0).unwrap_or(true),
        Err(_) => true,
    };
    let mut f = if fresh {
        std::fs::File::create(&q)?
    } else {
        std::fs::OpenOptions::new().create(true).append(true).open(&q)?
    };
    for p in paths {
        writeln!(f, "{}", p.display())?;
    }
    Ok(())
}

pub fn queue_read() -> Vec<PathBuf> {
    let text = std::fs::read_to_string(queue_path()).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            continue;
        }
        let p = PathBuf::from(line);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

pub fn queue_clear() {
    let _ = std::fs::remove_file(queue_path());
}

// ---------------------------------------------------------------- informe de la instalación

#[derive(Default)]
pub struct Report {
    pub steps: Vec<(String, Result<(), String>)>,
}

impl Report {
    fn ok(&mut self, what: impl Into<String>) {
        self.steps.push((what.into(), Ok(())));
    }
    fn bad(&mut self, what: impl Into<String>, why: impl ToString) {
        self.steps.push((what.into(), Err(why.to_string())));
    }
    pub fn failures(&self) -> usize {
        self.steps.iter().filter(|(_, r)| r.is_err()).count()
    }
    pub fn lines(&self) -> Vec<(bool, String)> {
        self.steps
            .iter()
            .map(|(what, r)| match r {
                Ok(()) => (true, what.clone()),
                Err(e) => (false, format!("{what}: {e}")),
            })
            .collect()
    }
}

// ---------------------------------------------------------------- registro

fn run(cmd: &str, args: &[String]) -> Result<(), String> {
    let out = Command::new(cmd)
        .args(args)
        .creation_flags_no_window()
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let msg = if msg.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { msg };
    Err(if msg.is_empty() { format!("{cmd} salio con {}", out.status) } else { msg })
}

/// Evita que se abra una consola negra cada vez que el instalador toca el registro.
trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

impl NoWindow for Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            self.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        self
    }
}

fn hkcu_key(key: &str) -> String {
    if key.starts_with("HKCU\\") || key.starts_with("HKEY_CURRENT_USER\\") {
        key.to_string()
    } else {
        format!(r"HKCU\{key}")
    }
}

fn reg_add(key: &str, values: &[(&str, &str)]) -> Result<(), String> {
    let key = hkcu_key(key);
    // `reg add` acepta un solo valor por invocación. Pasar varios /v o /ve en el
    // mismo comando hace que Windows interprete mal la clave o los argumentos.
    for (name, data) in values {
        let mut args: Vec<String> = vec!["add".into(), key.clone(), "/f".into()];
        // El valor por defecto requiere /ve; /v "" no establece el nombre visible.
        if name.is_empty() {
            args.extend(["/ve".into(), "/t".into(), "REG_SZ".into(), "/d".into(), (*data).into()]);
        } else {
            args.extend(["/v".into(), (*name).into(), "/t".into(), "REG_SZ".into(), "/d".into(), (*data).into()]);
        }
        run("reg", &args)?;
    }
    Ok(())
}

fn reg_del(key: &str) {
    let key = hkcu_key(key);
    let _ = run("reg", &["delete".into(), key, "/f".into()]);
}

// ---------------------------------------------------------------- verbos del menú contextual

struct Verb {
    key: String,
    label: Key,
    /// `%1` es el elemento pulsado, `%V` el fondo de la carpeta abierta.
    args: String,
}

fn verbs(exe: &Path) -> Vec<Verb> {
    let e = exe.display().to_string();
    let cmd = |tail: &str| format!("\"{e}\" {tail}");
    vec![
        // Archivos sueltos: «Copiar con RustCopy».
        Verb {
            key: r"Software\Classes\*\shell\RustCopyCopy".into(),
            label: Key::MenuCopy,
            args: cmd("--copy \"%1\""),
        },
        // Carpetas: copiarlas, o pegar dentro de ellas.
        Verb {
            key: r"Software\Classes\Directory\shell\RustCopyCopy".into(),
            label: Key::MenuCopy,
            args: cmd("--copy \"%1\""),
        },
        Verb {
            key: r"Software\Classes\Directory\shell\RustCopyPaste".into(),
            label: Key::MenuPaste,
            args: cmd("--paste \"%1\""),
        },
        // Fondo de una carpeta abierta: pegar aquí.
        Verb {
            key: r"Software\Classes\Directory\Background\shell\RustCopyPaste".into(),
            label: Key::MenuPaste,
            args: cmd("--paste \"%V\""),
        },
        // Raíces de unidad (C:\, D:\).
        Verb {
            key: r"Software\Classes\Drive\shell\RustCopyCopy".into(),
            label: Key::MenuCopy,
            args: cmd("--copy \"%1\""),
        },
        Verb {
            key: r"Software\Classes\Drive\shell\RustCopyPaste".into(),
            label: Key::MenuPaste,
            args: cmd("--paste \"%1\""),
        },
    ]
}

fn shortcut(lnk: &Path, target: &Path, arguments: &str, lang: Lang) -> Result<(), String> {
    if let Some(dir) = lnk.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');\
         $s.TargetPath='{}';$s.Arguments='{}';$s.WorkingDirectory='{}';\
         $s.IconLocation='{},0';$s.Description='{}';$s.Save()",
        ps(lnk),
        ps(target),
        ps(Path::new(arguments)),
        ps(target.parent().unwrap_or(Path::new("."))),
        ps(target),
        Key::AppName.text(lang),
    );
    run("powershell", &["-NoProfile".into(), "-ExecutionPolicy".into(), "Bypass".into(), "-Command".into(), script])
}

/// Las comillas simples de PowerShell se escapan doblandolas.
fn ps(p: impl AsRef<Path>) -> String {
    p.as_ref().display().to_string().replace('\'', "''")
}

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(crate::util::data_dir)
}

fn userprofile() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(crate::util::data_dir)
}

// ---------------------------------------------------------------- instalar / desinstalar

/// Instala desde `from` (el ejecutable que está corriendo o el que trae el instalador).
pub fn install(from: &Path, lang: Lang) -> Report {
    let mut rep = Report::default();
    let dir = install_dir();
    let exe = installed_exe();

    // 1. El programa.
    if let Some(parent) = exe.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            rep.bad("crear la carpeta", e);
            return rep;
        }
    }
    let same = std::fs::canonicalize(from).ok() == std::fs::canonicalize(&exe).ok();
    if same {
        rep.ok("programa ya en su sitio");
    } else {
        match std::fs::copy(from, &exe) {
            Ok(_) => rep.ok(format!("programa copiado a {}", exe.display())),
            Err(e) => {
                rep.bad("copiar el programa", e);
                return rep;
            }
        }
    }

    // 2. Menú contextual.
    for v in verbs(&exe) {
        let label = v.label.text(lang);
        let icon = exe.display().to_string();
        match reg_add(&v.key, &[("", label), ("Icon", &icon)]) {
            Ok(()) => {
                let cmdkey = format!("HKCU\\{}\\command", v.key);
                match reg_add(&cmdkey, &[("", &v.args)]) {
                    Ok(()) => rep.ok(format!("menu: {label}")),
                    Err(e) => rep.bad(format!("menu: {label}"), e),
                }
            }
            Err(e) => rep.bad(format!("menu: {label}"), e),
        }
    }

    // 3. Accesos directos: menú Inicio, Enviar a (sirve para varios archivos a la vez) y escritorio.
    let start = appdata().join(r"Microsoft\Windows\Start Menu\Programs\RustCopy.lnk");
    match shortcut(&start, &exe, "", lang) {
        Ok(()) => rep.ok("acceso en el menu Inicio"),
        Err(e) => rep.bad("acceso en el menu Inicio", e),
    }
    let sendto = appdata().join(r"Microsoft\Windows\SendTo\RustCopy.lnk");
    match shortcut(&sendto, &exe, "", lang) {
        Ok(()) => rep.ok("acceso en Enviar a"),
        Err(e) => rep.bad("acceso en Enviar a", e),
    }
    let desktop = userprofile().join("Desktop").join("RustCopy.lnk");
    match shortcut(&desktop, &exe, "", lang) {
        Ok(()) => rep.ok("acceso en el escritorio"),
        Err(e) => rep.bad("acceso en el escritorio", e),
    }

    // 4. Entrada en Aplicaciones (Configuracion > Aplicaciones) para poder desinstalar.
    let uninst_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustCopy";
    let exe_s = exe.display().to_string();
    match reg_add(
        uninst_key,
        &[
            ("DisplayName", "RustCopy"),
            ("DisplayVersion", env!("CARGO_PKG_VERSION")),
            ("Publisher", "StudioLexair"),
            ("InstallLocation", &dir.display().to_string()),
            ("DisplayIcon", &exe_s),
            ("UninstallString", &format!("\"{exe_s}\" --uninstall")),
            ("NoModify", "1"),
            ("NoRepair", "1"),
        ],
    ) {
        Ok(()) => rep.ok("entrada en Aplicaciones"),
        Err(e) => rep.bad("entrada en Aplicaciones", e),
    }

    rep
}

/// Quita verbos, accesos y la entrada de Aplicaciones. El programa en sí lo borra `remove_self`
/// después, porque un `.exe` no puede borrarse mientras se está ejecutando.
pub fn uninstall() -> Report {
    let mut rep = Report::default();

    for v in verbs(&installed_exe()) {
        reg_del(&format!("HKCU\\{}", v.key));
        rep.ok(format!("menu quitado: {}", Key::MenuCopy.text(Lang::Es)));
    }
    for lnk in [
        appdata().join(r"Microsoft\Windows\Start Menu\Programs\RustCopy.lnk"),
        appdata().join(r"Microsoft\Windows\SendTo\RustCopy.lnk"),
        userprofile().join("Desktop").join("RustCopy.lnk"),
    ] {
        if lnk.exists() {
            match std::fs::remove_file(&lnk) {
                Ok(()) => rep.ok(format!("quitado {}", lnk.display())),
                Err(e) => rep.bad(format!("quitar {}", lnk.display()), e),
            }
        }
    }
    reg_del(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustCopy");
    rep.ok("entrada de Aplicaciones quitada");
    queue_clear();
    rep
}

/// Borra la carpeta de instalación un par de segundos después de que el programa termine.
pub fn remove_self_later() {
    let dir = install_dir();
    #[cfg(windows)]
    {
        let cmd = format!(
            "timeout /t 2 /nobreak >nul & rmdir /s /q \"{}\"",
            dir.display()
        );
        let _ = Command::new("cmd")
            .args(["/C".to_string(), cmd])
            .creation_flags_no_window()
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_paths_are_hive_qualified_once() {
        assert_eq!(hkcu_key(r"Software\Classes\Directory\shell"), r"HKCU\Software\Classes\Directory\shell");
        assert_eq!(hkcu_key(r"HKCU\Software\Classes\Directory"), r"HKCU\Software\Classes\Directory");
    }

    #[test]
    fn queue_keeps_order_and_drops_repeats() {
        let dir = std::env::temp_dir().join(format!("rc-queue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("XDG_DATA_HOME", &dir);
        std::env::remove_var("LOCALAPPDATA");
        queue_append(&[PathBuf::from("/a/uno"), PathBuf::from("/a/dos")]).unwrap();
        queue_append(&[PathBuf::from("/a/dos"), PathBuf::from("/a/tres")]).unwrap();
        let got = queue_read();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[2], PathBuf::from("/a/tres"));
        queue_clear();
        assert!(queue_read().is_empty());
    }
}
