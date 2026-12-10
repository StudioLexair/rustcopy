# RustCopy

Copiar y mover archivos sin esperas: **una ventana** y **una línea de comandos** para Windows y
Linux, con cola, conflictos resueltos de antemano, verificación byte a byte y un **diario que
reanuda la copia** si se corta la luz.

- **Web con las descargas:** https://rustcopy.pages.dev
- **Descargar (Windows, sin instalador):** https://github.com/StudioLexair/rustcopy/releases/latest
- **Motor sin dependencias**, MIT, sin telemetría.

![La ventana de RustCopy copiando](docs/ventana-a-medias.png)

## Dos programas en uno

| Archivo | Qué es | Para qué |
|---|---|---|
| `RustCopy.exe` | la ventana (7 idiomas, detecta el idioma del sistema) | doble clic y a copiar |
| `rustcopy-cli.exe` | la línea de comandos | scripts, y ser el motor de copia de rustyfiles |

El `.exe` de Windows se compila con el runtime de C dentro (`+crt-static`), así que **no hace falta
tener Rust ni Visual C++ instalado** para usarlo: se copia y se abre.

## La ventana

Una sola pantalla, sin menús escondidos:

- **Origen**: lista de archivos y carpetas, con tamaño total. Se añaden con el selector, o
  **arrastrando** sobre la ventana.
- **Destino**: ruta editable, con selector de carpetas propio.
- **Opciones**: qué hacer si ya existe (preguntar, reemplazar, omitir, conservar ambos, solo si es
  más nuevo, solo si está incompleto), verificación (no / tamaño y fecha / byte a byte), archivos a
  la vez (1–8), límite de velocidad y diario reanudable.
- **En marcha**: porcentaje, barra, copiado/total, velocidad, tiempo restante, qué archivo va cada
  hilo, y una lista de resultados con su estado. **Pausar** de verdad, **cancelar** que limpia, y
  **abrir destino** al terminar.
- **Detecta rustyfiles** si está instalado y te da la ruta lista para pegar (un clic la copia).
- **Buscar actualizaciones** a mano: lee un JSON de la web y compara versiones. Nada más toca la red.
- Se le pueden pasar archivos por argumento (arrastrarlos sobre el `.exe`, o desde el
  Explorador) y arrancar sola:

  ```
  RustCopy.exe "C:\fotos" --dest "D:\backup" --limit 20M --threads 3 --go
  ```

- Todos los iconos están **dibujados en código** (líneas y formas): no hay ni un emoji ni un archivo
  de imagen.

## La línea de comandos

```
rustcopy-cli cp --dest <CARPETA> [ORIGEN...]
rustcopy-cli mv --dest <CARPETA> [ORIGEN...]
rustcopy-cli resume <DIARIO>
```

```
rustcopy cp --dest "D:\backup" "C:\fotos" --on-conflict newer --verify full
rustcopy cp --dest "D:\out" --from-list - --progress json     # lista NUL por stdin
```

Con `--progress json` stdout lleva solo eventos (`plan`, `file`, `progress`, `end`) y el texto humano
va a stderr, para que otro programa pinte su propia barra. `--results <fichero>` devuelve una línea
por archivo (`ok<TAB>origen<TAB>destino`) para reconstruir el deshacer.

Códigos de salida: `0` bien · `1` hubo fallos · `2` uso incorrecto · `3` conflicto sin resolver ·
`4` cancelado.

## Integración con rustyfiles

Instrucciones y parche de tres puntos: [docs/INTEGRACION-rustyfiles.md](docs/INTEGRACION-rustyfiles.md).
Para eso se usa `rustcopy-cli.exe` (la consola), no la ventana.

## Compilar

```bash
cargo test                                  # 39 pruebas
cargo build --release --bin rustcopy        # consola, sin dependencias
cargo build --release --bin rustcopy-gui --features gui   # ventana (eframe/egui)
```

Requisitos: Rust estable. En Windows, además, Visual Studio Build Tools con la carga de C++.

En GitHub Actions: pruebas en Ubuntu y Windows, `.exe` de Windows con `+crt-static`, Release al
etiquetar `v*`, y **la web se despliega sola** en Cloudflare Pages con `site/versions.json`
regenerado desde las releases (`scripts/gen_versions.py`).

## Licencia

MIT.
