# rustycopier

Un copiador y movedor de archivos para Windows (y Linux, para probar) pensado para que lo use un
gestor de archivos: cola, conflictos resueltos de antemano, verificación opcional, límite de
velocidad y **diario reanudable** si se corta la luz a mitad de una copia.

Nació de un caso concreto: **SuperCopier 4 ya no se desarrolla** (lo sustituyó UltraCopier) y solo
engancha las copias que arranca el Explorador, así que gestores modernos como
[rustyfiles](https://github.com/gelenmedya/rustyfiles) no lo ven. Este copiador habla con rustyfiles
por línea de comandos, sin ganchos ni extensiones del Explorador.

- **Sin dependencias**: un `.exe` de un solo fichero, nada que descargar al compilar, nada que auditar.
- **Sin límite de selección**: las rutas entran por `stdin` separadas por NUL, no por la línea de comandos.
- **Nunca deja un fichero a medias**: cada archivo se escribe como `.<nombre>.rustycopier-part` y solo
  se renombra cuando está completo (y verificado, si se pidió).
- **Reanudable**: un `done` por archivo en el diario; `rustycopier resume <diario>` sigue donde se cortó.

## Estado

v0.1.0. Esto es lo que ya hace:

| | |
|---|---|
| `cp` / `mv` | copiar y mover, uno o varios orígenes, ficheros o carpetas enteras |
| Conflictos | `ask`, `overwrite`, `skip`, `keep-both`, `newer` (solo si el original es más nuevo), `smaller` (solo si el destino está truncado) |
| Verificación | `none`, `quick` (tamaño y fecha), `full` (relee el destino y lo compara byte a byte con el origen) |
| Progreso | `plain` (una línea que se reescribe), `json` (eventos para que los lea un programa), `none` |
| Hilos | hasta 8 archivos a la vez (`--threads`) |
| Velocidad | `--limit 20M` global, con cubo de fichas compartido entre hilos |
| Reanudar | `resume <diario>`, y comprueba que lo ya copiado sigue existiendo antes de darlo por bueno |
| Seguro | `--dry-run` enseña el plan y no crea ni una carpeta; nunca copia una carpeta dentro de sí misma |

Todavía no: interfaz gráfica, bandeja del sistema, pausa interactiva (se usa el diario), lista de
CRC32 exportable, y rutas de más de 260 caracteres en Windows (haría falta el prefijo `\\?\`).

## Uso

```
rustycopier cp --dest <CARPETA> [ORIGEN...]
rustycopier mv --dest <CARPETA> [ORIGEN...]
rustycopier resume <DIARIO>
```

```
rustycopier cp --dest "D:\backup" "C:\fotos" --on-conflict newer --verify full
rustycopier mv --dest "E:\ordenado" "C:\descargas\a.zip" "C:\descargas\b.zip" --on-conflict skip --limit 40M
rustycopier cp --dest "D:\out" --from-list - --progress json   (lista NUL por stdin)
```

Opciones completas: `rustycopier --help`.

### El contrato con rustyfiles

```bat
:: rustyfiles lanza esto con la selección en stdin, separada por NUL
rustycopier.exe cp --dest "D:\destino" --from-list - --on-conflict keep-both --verify quick --progress json
```

Con `--progress json`, **stdout solo lleva eventos JSON** (uno por línea) y todo el texto humano va a
stderr, para que el gestor pueda pintar su propia barra:

```json
{"event":"plan","files":3,"bytes":3000005,"dirs":3,"skipped":0,"missing":0,"verify":"full"}
{"event":"file","status":"ok","src":"C:\\a.txt","dst":"D:\\out\\a.txt"}
{"event":"progress","done":1048576,"total":3000005,"speed":52428800,"eta":0.037}
{"event":"end","copied":3,"failed":0,"skipped":0,"bytes":3000005,"seconds":1.204,"journal":"...job-1.journal"}
```

Códigos de salida: `0` todo bien · `1` hubo fallos (o algún origen no existía) · `2` uso incorrecto
· `3` conflicto sin resolver / cancelado.

## Compilar y probar

```bash
cargo test              # 30 pruebas: 17 unitarias + 13 de extremo a extremo
cargo build --release   # target/release/rustycopier(.exe)
```

Requisitos: Rust estable (1.75 o más nuevo). En Windows, además, las Visual Studio Build Tools con la
carga "Desarrollo para escritorio con C++".

Con GitHub Actions: `.github/workflows/ci.yml` prueba en Ubuntu y Windows en cada push, y al empujar
una etiqueta `v*` compila los binarios de las dos plataformas y los cuelga de la Release.

```bash
git init && git add -A && git commit -m "rustycopier 0.1.0"
git remote add origin https://github.com/StudioLexair/rustycopier.git
git push -u origin main
git tag v0.1.0 && git push origin v0.1.0   # esto publica los .exe
```

## Integrarlo en rustyfiles

Instrucciones y el parche de tres puntos en [docs/INTEGRACION-rustyfiles.md](docs/INTEGRACION-rustyfiles.md).

## Licencia

MIT. Ver [LICENSE](LICENSE).
