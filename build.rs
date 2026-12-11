//! Empaqueta `RustCopy.exe` dentro del instalador.
//!
//! CI compila primero el programa, lo deja en `assets/RustCopy.exe` y después compila
//! `rustcopy-setup`, que lo lleva dentro con `include_bytes!`. Sin ese archivo el instalador se
//! construye igual (con el hueco vacío) para que `cargo check` y las pruebas no dependan de él.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // RustCopy debe poder realizar operaciones de copia en ubicaciones protegidas.
        // Windows mostrará el diálogo UAC al iniciar tanto la aplicación como el instalador.
        for bin in ["rustcopy-gui", "rustcopy-setup"] {
            println!("cargo:rustc-link-arg-bin={bin}=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
        }
    }
    println!("cargo:rerun-if-changed=assets/RustCopy.exe");
    println!("cargo:rerun-if-env-changed=RUSTCOPY_PAYLOAD");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let payload = match env::var("RUSTCOPY_PAYLOAD") {
        Ok(p) => PathBuf::from(p),
        Err(_) => Path::new("assets/RustCopy.exe").to_path_buf(),
    };
    match fs::read(&payload) {
        Ok(bytes) if !bytes.is_empty() => {
            println!("cargo:warning=instalador con {} dentro ({} bytes)", payload.display(), bytes.len());
            fs::write(out.join("payload.bin"), bytes).expect("escribir payload.bin");
        }
        _ => {
            println!("cargo:warning=sin {}: el instalador se compila vacio (solo para CI completa)", payload.display());
            fs::write(out.join("payload.bin"), b"").expect("escribir payload.bin");
        }
    }
}
