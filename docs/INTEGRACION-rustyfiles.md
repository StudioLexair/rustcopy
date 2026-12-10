# Integrar RustCopy en rustyfiles

> **Ojo con los dos ejecutables.** El proyecto publica dos: **`RustCopy.exe`** es la ventana (no
> escribe nada en stdout, así que no sirve para esto) y **`rustcopy-cli.exe`** es la línea de comandos,
> que es la que rustyfiles tiene que lanzar. En este documento, todos los comandos usan
> `rustcopy-cli.exe`.

Esta es la parte que de verdad os interesa: hacer que las copias que arranca rustyfiles pasen por
vuestro copiador, sin ganchos del Explorador y sin depender de SuperCopier 4.

> **Aviso honesto antes de empezar.** Este documento es una receta comprobada contra el código fuente
> real de rustyfiles (he clonado el repositorio y he leído los ficheros que se citan), pero **no es un
> diff compilado**: no lo he podido compilar porque rustyfiles exige Rust 1.95 o más nuevo y Visual
> Studio Build Tools, y el entorno donde está escrito el copiador es Linux con Rust 1.85. Los dos
> únicos puntos que hay que adaptar a mano están marcados con **TODO**.

## 1. Dónde está el punto de enchufe

rustyfiles tiene los dos motores de copia perfectamente separados, y **una sola línea de decisión**
entre ellos:

| Qué | Dónde |
|---|---|
| Motor propio | `crates/rf-win/src/fastcopy.rs` |
| Motor de Windows (`IFileOperation`) | `crates/rf-win/src/fileops.rs` |
| La decisión | `crates/rf-app/src/status_center.rs`, ~línea 1128 |
| El interruptor "Hızlı dosya işlemleri" | `settings.rs:1260` (`fast_file_ops`), UI en `settings_view.rs:5136` |
| Lo que la interfaz lee para la barra | `fileops::Tracker`: `bytes: Arc<ByteProgress>`, `cancel`, `results`, `failures` |

La decisión, tal como está hoy:

```rust
let r = if fast && !is_shell_name(&dest) && !sources.iter().any(|s| is_shell_name(s)) {
    rf_win::fastcopy::transfer(kind, &sources, &dest, t.clone())
} else {
    fileops::transfer_tracked(kind, &sources, &dest, t.clone())
};
```

El plan es meter **una tercera rama delante** que llame a `rustcopy-cli.exe`. Y no se pierde nada
importante, porque el copiador está diseñado para devolverle a rustyfiles lo que necesita: bytes para
la barra (`--progress json`), cancelación (`child.kill()`), y la lista de lo copiado para **Deshacer**
(`--results`, en texto escapado, sin JSON dentro de rutas).

## 2. Vía rápida: una variable de entorno (sin tocar la interfaz)

Para probar la idea **hoy**, antes de pelearse con ajustes y traducciones. Añadid esto a
`crates/rf-app/src/status_center.rs`:

```rust
/// Vía rápida para probar la idea: `set RUSTYFILES_COPIER=C:\tools\rustcopy-cli.exe`
/// Vacía o sin definir, rustyfiles copia como siempre.
fn external_copier() -> Option<std::path::PathBuf> {
    std::env::var_os("RUSTYFILES_COPIER").map(std::path::PathBuf::from)
}

/// Cede la copia o el movimiento a un programa externo y le cuenta a rustyfiles lo que pasa.
fn run_external_copier(
    program: &std::path::Path,
    kind: fileops::Transfer,
    sources: &[std::path::PathBuf],
    dest: &std::path::Path,
    t: &fileops::Tracker,
) -> anyhow::Result<bool> {
    use std::io::{BufRead, BufReader, Write};

    let verb = match kind {
        fileops::Transfer::Copy => "cp",
        fileops::Transfer::Move => "mv",
    };
    let results_path = std::env::temp_dir().join(format!("rf-copier-{}.txt", std::process::id()));

    let mut child = std::process::Command::new(program)
        .arg(verb)
        .arg("--dest").arg(dest)
        .arg("--from-list").arg("-")          // la lista va por stdin
        .arg("--on-conflict").arg("keep-both") // v1: ver §4
        .arg("--verify").arg("quick")
        .arg("--progress").arg("json")
        .arg("--results").arg(&results_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()?;

    // 20.000 ficheros no caben en una línea de comandos de Windows; por stdin, sí.
    {
        let mut list = std::io::BufWriter::new(child.stdin.take().expect("stdin"));
        for s in sources {
            list.write_all(s.to_string_lossy().as_bytes())?;
            list.write_all(b"\0")?;
        }
        list.flush()?;
    }

    // Progreso en la barra de rustyfiles, y cancelación desde su botón.
    let bytes = t.bytes.clone();
    let cancel = t.cancel.clone();
    let mut failed = false;
    for line in BufReader::new(child.stdout.take().expect("stdout")).lines() {
        let line = line?;
        if let (Some(total), Some(done)) = (json_u64(&line, "total"), json_u64(&line, "done")) {
            if total > 0 {
                bytes.set(done, total);
            }
        }
        if line.contains("\"status\":\"fail\"") {
            failed = true;
        }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait()?;

    // Deshacer: una línea por fichero, `ok<TAB>origen<TAB>destino`, con los campos escapados.
    if let Ok(text) = std::fs::read_to_string(&results_path) {
        let mut out = t.results.lock().unwrap();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() == 3 && f[0] == "ok" {
                out.push((
                    std::path::PathBuf::from(copier_unesc(f[1])),
                    std::path::PathBuf::from(copier_unesc(f[2])),
                ));
            }
        }
    }
    let _ = std::fs::remove_file(&results_path);

    Ok(status.success() && !failed)
}

/// El valor de `"clave":123` en una línea de las que escribe el copiador, sin meter una
/// biblioteca de JSON en el proyecto por esto.
fn json_u64(line: &str, key: &str) -> Option<u64> {
    let at = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &line[at..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Deshace el escapado del fichero de resultados (`\\`, `\t`, `\n`, `\r`).
fn copier_unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
```

Y la rama nueva, justo antes de la que ya existe:

```rust
let external = external_copier();
let r = if let Some(program) = external.as_deref() {
    run_external_copier(program, kind, &sources, &dest, &t)
} else if fast && !is_shell_name(&dest) && !sources.iter().any(|s| is_shell_name(s)) {
    rf_win::fastcopy::transfer(kind, &sources, &dest, t.clone())
} else {
    fileops::transfer_tracked(kind, &sources, &dest, t.clone())
};
```

Compilación y prueba, sin tocar vuestros ajustes reales:

```powershell
$env:RUSTYFILES_CONFIG_DIR = "$env:TEMP\rf-test"; $env:RUSTYFILES_MULTI_INSTANCE = "1"
$env:RUSTYFILES_COPIER = "C:\tools\rustcopy-cli.exe"
cargo run --release -p rf-app --bin rustyfiles -- C:\una\carpeta
```

Si sale bien, quitar la variable y pasar al paso 3.

## 3. Vía definitiva: dos ajustes, una fila en Ajustes y su traducción

### 3.1 Los ajustes (`crates/rf-app/src/settings.rs`)

Junto a `pub fast_file_ops: bool` (línea ~1260):

```rust
/// Ruta del programa externo de copia. Vacío: rustyfiles copia con sus motores.
pub copier_program: String,
/// Argumentos extra antes de la lista de ficheros, si el programa los necesita.
pub copier_args: String,
```

Y en el `Default` (línea ~1868, donde está `fast_file_ops: true`):

```rust
copier_program: String::new(),
copier_args: String::new(),
```

### 3.2 La fila (`crates/rf-app/src/settings_view.rs`, junto a la tarjeta "Hızlı dosya işlemleri")

```rust
card(
    p,
    L::Zap,
    t!("Dış kopyalama programı"),
    Some(t!("Kopyalama ve taşıma bu programın motoruna devredilir (örneğin RustCopy). Boşsa rustyfiles kendi motorunu kullanır.")),
    /* TODO: el control. Un campo de texto con la ruta y un botón que abra el selector
       de programas que ya usa el proyecto (crates/rf-app/src/picker.rs) y escriba
       `s.copier_program`. En esta pantalla el buscador usa
       `crate::text_menu::input(&search)`; el patrón de fila con botón es el de `link_row`. */
    control,
),
```

Sugerencia de redacción en turco: **"Dış kopyalama programı"** (programa de copia externo). La regla
del proyecto es que el texto va en turco con su inglés en `crates/rf-app/src/i18n_en.rs`; si no
estáis seguros del turco, escribid el inglés y decidlo en el PR — el mantenedor lo pule y lanza las
traducciones con `scripts/i18n_*.py`.

Y en `status_center.rs`, en vez de la variable de entorno:

```rust
let external = { let s = cx.global::<crate::settings::Settings>(); if s.copier_program.is_empty() { None } else { Some(std::path::PathBuf::from(&s.copier_program)) } };
```

### 3.3 El diálogo de conflictos (opcional, fase 2)

Hoy el parche pasa `--on-conflict keep-both`. Para comportarse como el resto de rustyfiles hay dos
caminos:

- **Fácil**: leer `s.copy_verify` y la preferencia que ya existe en el diálogo de conflictos y
  traducirla a `--on-conflict overwrite|skip|keep-both` antes de lanzar.
- **Completo**: lanzar el copiador con `--on-conflict ask` no sirve, porque su consola no es la de
  rustyfiles. Lo correcto sería añadir al copiador un modo `--ask-on-pipe`: pregunta por un *named
  pipe* con el mismo formato que el diálogo de rustyfiles. Es la siguiente pieza que merece la pena
  escribir en RustCopy, y ya está en su hoja de ruta.

## 4. Qué se conserva y qué se pierde

| | Con el parche |
|---|---|
| Barra de progreso de rustyfiles | **Sí**, alimentada por los eventos `progress` del copiador |
| Botón de cancelar | **Sí** (`child.kill()`; el diario permite reanudar) |
| Deshacer (Ctrl+Z) | **Sí**, desde el fichero `--results` |
| Diálogo de conflictos propio de rustyfiles | **No** en la v1 (política fija); fase 2 |
| Copiar a un móvil (MTP/FTP) | **No**: eso solo lo alcanza el motor de Windows. El parche debe dejar la rama externa *después* de la comprobación `is_shell_name`, o sea: si hay nombres de shell a un lado u otro, seguir usando `fileops` |
| Verificación byte a byte | **Sí**, con `--verify quick` o `full` (más lento) |
| Diario propio de rustyfiles (`fastcopy` journal) | **No**: el del copiador. No se pisan porque son ficheros distintos |

Para respetar MTP/FTP, la condición de la rama externa debería ser:

```rust
let shell_involved = is_shell_name(&dest) || sources.iter().any(|s| is_shell_name(s));
let r = if let (Some(program), false) = (external.as_deref(), shell_involved) { … }
```

## 5. El PR

El repositorio es MIT y su `CONTRIBUTING.md` pide: **un cambio por PR**, ajustes nuevos **apagados por
defecto**, texto turco + inglés, comentarios que expliquen el *porqué* en inglés, y pruebas para lo
que pueda romperse.

Propuesta de orden, que además os da tres PRs pequeños en vez de uno grande:

1. El parche de la §2 detrás de la variable de entorno — *"Hand copies and moves to an external
   program"*, cerrando el issue **[#615](https://github.com/gelenmedya/rustyfiles/issues/615)**, que
   es justo esta petición y está en *Backlog*. Citad también **[#1409](https://github.com/gelenmedya/rustyfiles/issues/1409)**
   y **[#23](https://github.com/gelenmedya/rustyfiles/issues/23)**: hay tres personas esperando esto.
   En el PR, decid que el programa externo es vuestro copiador MIT con su enlace, y que el contrato
   está documentado (sección 7 de este documento).
2. La fila en Ajustes, cuando el mantenedor diga que la idea le vale.
3. `--on-conflict ask` por *named pipe*, ya en RustCopy.

Antes de escribir el PR, abrid un comentario en #615 diciendo que estáis en ello (la regla del repo es
avisar para que dos personas no construyan lo mismo). El mantenedor responde en horas o días: cerró
cosas de #23 en la 0.8.0 en 48 horas.

## 6. Si preferís no tocar rustyfiles

Alternativas sin parche, por si el socio quiere resultados esta semana:

- **Arrastrar** los archivos desde rustyfiles a una ventana del copiador (cuando tenga interfaz).
- Copiar con el menú contextual de Explorer y pegar en una ventana del Explorador: así la copia la
  arranca Explorer, que es lo que SuperCopier 4 sí ve.
- Usar rustyfiles para navegar y `RustCopy cp --dest … --from-list …` desde un `.bat` con la lista
  que generéis vosotros.

## 7. Anexo: el contrato completo del copiador

```
RustCopy cp|mv --dest <CARPETA> [--from-list -] [--list-sep nul|nl]
          [--on-conflict ask|overwrite|skip|keep-both|newer|smaller]
          [--verify none|quick|full] [--threads N] [--limit 20M]
          [--progress plain|json|none] [--results FICHERO]
          [--journal-dir CARPETA | --no-journal] [--dry-run] [-q] [-v]
RustCopy resume <DIARIO>
```

- **Lista de entrada**: rutas separadas por NUL (`--list-sep nul`, por defecto) o por salto de línea.
- **Eventos JSON en stdout** (uno por línea, nada más en stdout):
  `plan`, `file` (`status`: `ok`/`skip`/`fail`), `progress` (`done`, `total`, `speed`, `eta`), `end`.
- **Fichero `--results`**: `ok<TAB>origen<TAB>destino` o `fail<TAB>origen<TAB>motivo`, con los campos
  escapados (`\\`, `\t`, `\n`, `\r`).
- **Códigos de salida**: `0` bien · `1` hubo fallos · `2` uso incorrecto · `3` conflicto sin resolver.
- **Diario**: `%LOCALAPPDATA%\RustCopy\jobs\job-<ms>.journal`, o `--journal-dir`.
