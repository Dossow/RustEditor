//! Descubrimiento y ejecución silenciosa de herramientas externas (FFmpeg y Blur).

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Bandera de Windows para evitar que se abran ventanas de consola negras.
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Rutas detectadas de las herramientas externas utilizadas por RustMux.
#[derive(Debug, Clone, Default)]
pub struct ExternalTools {
    /// Ruta al ejecutable de FFmpeg (del sistema o incluido en `blur/lib/ffmpeg`).
    pub ffmpeg_path: Option<PathBuf>,
    /// Ruta al ejecutable de Blur (`blur/blur.exe`).
    pub blur_exe_path: Option<PathBuf>,
    /// Ruta al ejecutable de `yt-dlp` (para descargar música desde YouTube).
    pub ytdlp_path: Option<PathBuf>,
}

impl ExternalTools {
    /// Descubre automáticamente `ffmpeg`, `blur.exe` y `yt-dlp` en el sistema o en rutas relativas.
    pub fn discover() -> Self {
        let ffmpeg_path = find_ffmpeg();
        let blur_exe_path = find_blur_exe();
        let ytdlp_path = find_ytdlp();
        Self {
            ffmpeg_path,
            blur_exe_path,
            ytdlp_path,
        }
    }

    /// Devuelve el directorio raíz de `blur` (necesario como `current_dir` al invocar `blur.exe`).
    pub fn blur_dir(&self) -> Option<PathBuf> {
        self.blur_exe_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    /// Devuelve la ruta al archivo `.blur-config.cfg` incluido junto a `blur.exe`, si existe.
    pub fn default_blur_cfg_path(&self) -> Option<PathBuf> {
        let dir = self.blur_dir()?;
        let hidden = dir.join(".blur-config.cfg");
        if hidden.is_file() {
            return Some(hidden);
        }
        let normal = dir.join("blur-config.cfg");
        if normal.is_file() {
            return Some(normal);
        }
        None
    }

    /// Verifica si la ruta de `ffmpeg` es usable.
    pub fn has_ffmpeg(&self) -> bool {
        self.ffmpeg_path.is_some()
    }

    /// Verifica si `blur.exe` existe en disco.
    pub fn has_blur(&self) -> bool {
        self.blur_exe_path
            .as_ref()
            .is_some_and(|p| p.is_file())
    }

    /// Verifica si `yt-dlp` está disponible.
    pub fn has_ytdlp(&self) -> bool {
        self.ytdlp_path.is_some()
    }
}

/// Ruta por defecto donde instalar/actualizar `yt-dlp.exe`.
pub fn default_ytdlp_install_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let tools_dir = dir.join("tools");
            if std::fs::create_dir_all(&tools_dir).is_ok() {
                return tools_dir.join("yt-dlp.exe");
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let tools_dir = cwd.join("tools");
        if std::fs::create_dir_all(&tools_dir).is_ok() {
            return tools_dir.join("yt-dlp.exe");
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let tools_dir = PathBuf::from(local_app).join("RustMux").join("tools");
        let _ = std::fs::create_dir_all(&tools_dir);
        return tools_dir.join("yt-dlp.exe");
    }
    PathBuf::from("tools/yt-dlp.exe")
}

/// Carpeta por defecto para guardar la música descargada desde YouTube.
pub fn default_music_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let music = PathBuf::from(profile).join("Music").join("RustMux");
        if std::fs::create_dir_all(&music).is_ok() {
            return music;
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let music = cwd.join("music");
        let _ = std::fs::create_dir_all(&music);
        return music;
    }
    PathBuf::from("music")
}

/// Busca `ffmpeg` en el `PATH` del sistema o en la carpeta `blur/lib/ffmpeg/`.
fn find_ffmpeg() -> Option<PathBuf> {
    // 1. Probar si `ffmpeg` está disponible en el PATH del sistema.
    if is_command_available("ffmpeg", "-version") {
        return Some(PathBuf::from("ffmpeg"));
    }

    // 2. Buscar en rutas relativas al directorio actual y al ejecutable.
    let relative_candidates = [
        "blur/lib/ffmpeg/ffmpeg.exe",
        "blur/lib/ffmpeg/ffmpeg",
        "ffmpeg.exe",
        "ffmpeg",
    ];
    find_in_base_dirs(&relative_candidates)
}

/// Busca `blur.exe` en rutas relativas al directorio actual y al ejecutable.
fn find_blur_exe() -> Option<PathBuf> {
    let relative_candidates = ["blur/blur.exe", "blur.exe"];
    find_in_base_dirs(&relative_candidates)
}

/// Busca `yt-dlp` en el `PATH`, rutas relativas del proyecto o `%LOCALAPPDATA%\RustMux\tools`.
fn find_ytdlp() -> Option<PathBuf> {
    if is_command_available("yt-dlp", "--version") {
        return Some(PathBuf::from("yt-dlp"));
    }

    let relative_candidates = [
        "tools/yt-dlp.exe",
        "yt-dlp.exe",
        "blur/lib/yt-dlp.exe",
        "tools/yt-dlp",
        "yt-dlp",
    ];
    if let Some(found) = find_in_base_dirs(&relative_candidates) {
        return Some(found);
    }

    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_app)
            .join("RustMux")
            .join("tools")
            .join("yt-dlp.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Busca un archivo en el directorio actual y en los directorios padre cercanos al binario.
fn find_in_base_dirs(relative_candidates: &[&str]) -> Option<PathBuf> {
    let mut base_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        base_dirs.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            base_dirs.push(exe_dir.to_path_buf());
            if let Some(p1) = exe_dir.parent() {
                base_dirs.push(p1.to_path_buf());
                if let Some(p2) = p1.parent() {
                    base_dirs.push(p2.to_path_buf());
                    if let Some(p3) = p2.parent() {
                        base_dirs.push(p3.to_path_buf());
                    }
                }
            }
        }
    }

    for base in base_dirs {
        for rel in relative_candidates {
            let candidate = base.join(rel);
            if candidate.is_file() {
                let resolved = candidate.canonicalize().unwrap_or(candidate);
                let s = resolved.to_string_lossy();
                if let Some(stripped) = s.strip_prefix(r"\\?\") {
                    return Some(PathBuf::from(stripped));
                }
                return Some(resolved);
            }
        }
    }
    None
}

/// Comprueba si un comando está disponible en el `PATH`.
fn is_command_available(cmd: &str, version_flag: &str) -> bool {
    let mut command = silent_command(Path::new(cmd));
    command
        .arg(version_flag)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Crea un `Command` que en Windows no abre ventana de consola (`CREATE_NO_WINDOW`).
pub fn silent_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Termina un árbol de procesos completo (útil para cerrar `blur.exe` -> `vspipe.exe` / `ffmpeg.exe`).
pub fn kill_process_tree(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        let _ = silent_command(Path::new("taskkill"))
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = silent_command(Path::new("kill"))
            .args(["-9", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}
