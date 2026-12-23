//! Script de compilación: en Windows copia `WebView2Loader.dll` junto al ejecutable
//! porque `webview2-com-sys` enlaza dinámicamente en el toolchain `x86_64-pc-windows-gnu`.

use std::path::{Path, PathBuf};

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default().as_str() {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => "x64",
    };

    let Ok(out_dir_str) = std::env::var("OUT_DIR") else {
        return;
    };
    let out_dir = PathBuf::from(out_dir_str);

    // Subir desde OUT_DIR hasta localizar el directorio `build` (compatible con Cargo clásico y 1.100+).
    let Some(build_dir) = out_dir
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .map(Path::to_path_buf)
    else {
        return;
    };
    let Some(profile_dir) = build_dir.parent() else {
        return;
    };

    if let Some(dll_src) = find_webview2_loader(&build_dir, arch_dir)
        .or_else(|| find_in_cargo_registry(arch_dir))
    {
        let dll_dst = profile_dir.join("WebView2Loader.dll");
        if let Err(e) = std::fs::copy(&dll_src, &dll_dst) {
            println!(
                "cargo:warning=No se pudo copiar WebView2Loader.dll desde {} hacia {}: {e}",
                dll_src.display(),
                dll_dst.display()
            );
        }
    } else {
        println!(
            "cargo:warning=No se encontró {arch_dir}/WebView2Loader.dll en {} ni en el registro de Cargo.",
            build_dir.display()
        );
    }

    println!("cargo:rerun-if-changed=build.rs");
}

/// Respaldo determinístico si `build.rs` corre en paralelo antes que `webview2-com-sys`.
fn find_in_cargo_registry(arch_dir: &str) -> Option<PathBuf> {
    let cargo_home = std::env::var("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("USERPROFILE").map(|u| PathBuf::from(u).join(".cargo")))
        .ok()?;
    let reg_src = cargo_home.join("registry").join("src");
    let indices = std::fs::read_dir(reg_src).ok()?;
    for index in indices.flatten() {
        let Ok(crates) = std::fs::read_dir(index.path()) else {
            continue;
        };
        for cr in crates.flatten() {
            let name = cr.file_name().to_string_lossy().to_lowercase();
            if name.starts_with("webview2-com-sys-") {
                let candidate = cr.path().join(arch_dir).join("WebView2Loader.dll");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Busca recursivamente `<arch>/WebView2Loader.dll` dentro de subcarpetas `webview2-com-sys*`.
fn find_webview2_loader(build_dir: &Path, arch_dir: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(build_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.starts_with("webview2-com-sys") {
            continue;
        }
        if let Some(found) = walk_for_dll(&entry.path(), arch_dir, 5) {
            return Some(found);
        }
    }
    None
}

fn walk_for_dll(dir: &Path, arch_dir: &str, depth: usize) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let candidate = dir.join(arch_dir).join("WebView2Loader.dll");
    if candidate.is_file() {
        return Some(candidate);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = walk_for_dll(&path, arch_dir, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}
