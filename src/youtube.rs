//! Descarga de música desde YouTube usando `yt-dlp.exe` y conversión con `ffmpeg.exe`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::Serialize;

use crate::media::probe_media;
use crate::server::SharedState;
use crate::tools::{kill_process_tree, silent_command};

const YTDLP_RELEASE_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";

/// Opciones solicitadas para descargar audio desde YouTube.
#[derive(Debug, Clone)]
pub struct YoutubeDownloadOptions {
    pub url: String,
    /// Formato de salida deseado: `"mp3"`, `"wav"`, `"m4a"` o `"opus"`.
    pub format: String,
    pub output_dir: PathBuf,
    pub auto_add: bool,
    pub track_idx: usize,
    pub playhead: f64,
}

/// Estado observable de la descarga de música desde YouTube.
#[derive(Debug, Clone, Serialize)]
pub struct YoutubeDownloadProgress {
    pub stage: String,
    pub fraction: f32,
    pub logs: Vec<String>,
    pub finished: bool,
    pub error: Option<String>,
    pub saved_path: Option<String>,
    pub asset_name: Option<String>,
}

impl Default for YoutubeDownloadProgress {
    fn default() -> Self {
        Self {
            stage: "Preparando descarga desde YouTube...".into(),
            fraction: 0.0,
            logs: Vec::new(),
            finished: false,
            error: None,
            saved_path: None,
            asset_name: None,
        }
    }
}

impl YoutubeDownloadProgress {
    fn push_log(&mut self, line: String) {
        self.logs.push(line);
        if self.logs.len() > 250 {
            let drain = self.logs.len() - 250;
            self.logs.drain(0..drain);
        }
    }
}

/// Manejador de un trabajo de descarga de YouTube ejecutándose en segundo plano.
pub struct YoutubeDownloadJob {
    pub progress: Arc<Mutex<YoutubeDownloadProgress>>,
    cancel_flag: Arc<AtomicBool>,
}

impl YoutubeDownloadJob {
    pub fn start(
        state: Arc<Mutex<SharedState>>,
        ytdlp_path: PathBuf,
        ffmpeg_path: PathBuf,
        opts: YoutubeDownloadOptions,
    ) -> Self {
        let progress = Arc::new(Mutex::new(YoutubeDownloadProgress::default()));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let prog_clone = Arc::clone(&progress);
        let cancel_clone = Arc::clone(&cancel_flag);

        std::thread::spawn(move || {
            let res = run_youtube_pipeline(
                &state,
                &ytdlp_path,
                &ffmpeg_path,
                &opts,
                &cancel_clone,
                &prog_clone,
            );
            if let Ok(mut st) = prog_clone.lock() {
                st.finished = true;
                match res {
                    Ok((saved, name)) => {
                        st.stage = "Música descargada y cargada".into();
                        st.fraction = 1.0;
                        st.saved_path = Some(saved.display().to_string());
                        st.asset_name = Some(name);
                    }
                    Err(err) => {
                        st.stage = "Descarga detenida".into();
                        st.error = Some(err);
                    }
                }
            }
        });

        Self {
            progress,
            cancel_flag,
        }
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> YoutubeDownloadProgress {
        self.progress
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

/// Valida que la cadena sea una URL `http`/`https` de YouTube o `youtu.be`.
pub fn validate_youtube_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Ingresa una URL de YouTube.".into());
    }
    if trimmed.starts_with('-') {
        return Err("URL inválida.".into());
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "La URL debe comenzar con http:// o https://".to_string())?;

    let host_part = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let host = host_part.split(':').next().unwrap_or("");

    let allowed = matches!(
        host,
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be"
    );
    if !allowed {
        return Err(
            "Solo se permiten enlaces de YouTube (youtube.com, music.youtube.com o youtu.be)."
                .into(),
        );
    }
    Ok(trimmed.to_string())
}

/// Extrae el porcentaje (`0.0..=100.0`) de una línea de progreso de `yt-dlp`.
pub fn parse_ytdlp_percent(line: &str) -> Option<f32> {
    static RE_PCT: OnceLock<Regex> = OnceLock::new();
    let re = RE_PCT.get_or_init(|| Regex::new(r"\[download\]\s+(\d+(?:\.\d+)?)%").unwrap());
    let cap = re.captures(line)?;
    let val: f32 = cap[1].parse().ok()?;
    Some(val.clamp(0.0, 100.0))
}

/// Limpia caracteres no válidos en Windows para usar un nombre base seguro.
pub fn sanitize_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    let truncated: String = trimmed.chars().take(90).collect();
    if truncated.is_empty() {
        "youtube_audio".to_string()
    } else {
        truncated
    }
}

/// Descarga el ejecutable oficial `yt-dlp.exe` usando `curl.exe` incluido en Windows.
pub fn download_ytdlp_binary(dest: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "No se pudo crear la carpeta {}: {e}",
                    parent.display()
                )
            })?;
        }
    }

    let curl = if Path::new(r"C:\Windows\System32\curl.exe").is_file() {
        PathBuf::from(r"C:\Windows\System32\curl.exe")
    } else {
        PathBuf::from("curl")
    };

    let output = silent_command(&curl)
        .args([
            "-L",
            "-f",
            "--silent",
            "--show-error",
            "-o",
            &dest.to_string_lossy(),
            YTDLP_RELEASE_URL,
        ])
        .output()
        .map_err(|e| format!("No se pudo ejecutar curl para descargar yt-dlp.exe: {e}"))?;

    if !output.status.success() || !dest.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "No se pudo descargar yt-dlp.exe desde GitHub: {}",
            stderr.trim()
        ));
    }

    Ok(dest.to_path_buf())
}

fn unique_output_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let base = sanitize_stem(stem);
    let candidate = dir.join(format!("{base}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..=999 {
        let next = dir.join(format!("{base}_{i}.{ext}"));
        if !next.exists() {
            return next;
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    dir.join(format!("{base}_{ts}.{ext}"))
}

fn run_youtube_pipeline(
    state: &Arc<Mutex<SharedState>>,
    ytdlp_path: &Path,
    ffmpeg_path: &Path,
    opts: &YoutubeDownloadOptions,
    cancel_flag: &Arc<AtomicBool>,
    progress: &Arc<Mutex<YoutubeDownloadProgress>>,
) -> Result<(PathBuf, String), String> {
    let url = validate_youtube_url(&opts.url)?;
    let fmt = match opts.format.trim().to_lowercase().as_str() {
        "wav" => "wav",
        "m4a" => "m4a",
        "opus" | "ogg" => "opus",
        _ => "mp3",
    };

    std::fs::create_dir_all(&opts.output_dir).map_err(|e| {
        format!(
            "No se pudo crear la carpeta de salida {}: {e}",
            opts.output_dir.display()
        )
    })?;

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!("rustmux_yt_{}_{ts}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("No se pudo crear carpeta temporal: {e}"))?;

    // Etapa 1: descargar el mejor flujo de audio crudo con yt-dlp.exe.
    if let Ok(mut st) = progress.lock() {
        st.stage = "Etapa 1/3: Descargando audio de YouTube...".into();
        st.fraction = 0.05;
        st.push_log(format!("URL: {url}"));
    }

    let output_tmpl = tmp_dir.join("%(title).80s_%(id)s.%(ext)s");
    let mut child = silent_command(ytdlp_path)
        .args([
            "--no-playlist",
            "--newline",
            "--restrict-filenames",
            "-f",
            "bestaudio/best",
            "--print",
            "after_move:filepath",
            "-o",
            &output_tmpl.to_string_lossy(),
            "--",
            &url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!("No se pudo iniciar yt-dlp.exe: {e}")
        })?;

    let pid = child.id();
    let downloaded_path_holder: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));

    let stdout_handle = child.stdout.take().map(|out| {
        let prog = Arc::clone(progress);
        let holder = Arc::clone(&downloaded_path_holder);
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(pct) = parse_ytdlp_percent(trimmed) {
                    if let Ok(mut st) = prog.lock() {
                        st.fraction = 0.05 + (pct / 100.0) * 0.70;
                    }
                } else {
                    if Path::new(trimmed).is_file() {
                        if let Ok(mut h) = holder.lock() {
                            *h = Some(PathBuf::from(trimmed));
                        }
                    }
                    if let Ok(mut st) = prog.lock() {
                        st.push_log(trimmed.to_string());
                    }
                }
            }
        })
    });

    let stderr_handle = child.stderr.take().map(|err| {
        let prog = Arc::clone(progress);
        std::thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if let Ok(mut st) = prog.lock() {
                        st.push_log(format!("[yt-dlp] {trimmed}"));
                    }
                }
            }
        })
    });

    let status = loop {
        if cancel_flag.load(Ordering::Relaxed) {
            kill_process_tree(pid);
            let _ = child.wait();
            if let Some(h) = stdout_handle {
                let _ = h.join();
            }
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err("Descarga cancelada por el usuario.".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!("Error esperando a yt-dlp.exe: {e}"));
            }
        }
    };

    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }

    if !status.success() {
        let extra_hint = progress
            .lock()
            .map(|st| {
                let joined = st.logs.join(" ").to_lowercase();
                if joined.contains("sign in") || joined.contains("bot") || joined.contains("captcha")
                {
                    " YouTube solicitó verificación de sesión/anti-bot. Intenta con otro enlace público o actualiza yt-dlp.exe."
                } else {
                    ""
                }
            })
            .unwrap_or("");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(format!(
            "yt-dlp.exe falló con código {status}.{extra_hint} Revisa los logs para más detalles."
        ));
    }

    // Encontrar el archivo descargado en tmp_dir (usando la ruta impresa o escaneando el directorio).
    let raw_audio = downloaded_path_holder
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            std::fs::read_dir(&tmp_dir)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.is_file())
        })
        .ok_or_else(|| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            "No se encontró el archivo descargado por yt-dlp.".to_string()
        })?;

    // Etapa 2: convertir con ffmpeg.exe al formato elegido.
    if let Ok(mut st) = progress.lock() {
        st.stage = format!("Etapa 2/3: Convirtiendo audio a {}...", fmt.to_uppercase());
        st.fraction = 0.78;
        st.push_log(format!("Convirtiendo {} -> .{fmt}", raw_audio.display()));
    }

    let raw_stem = raw_audio
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("youtube_audio");
    let final_path = unique_output_path(&opts.output_dir, raw_stem, fmt);

    let mut ff_args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-i".to_string(),
        raw_audio.to_string_lossy().to_string(),
        "-vn".to_string(),
    ];

    match fmt {
        "wav" => ff_args.extend(["-c:a".into(), "pcm_s16le".into()]),
        "m4a" => ff_args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]),
        "opus" => ff_args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), "160k".into()]),
        _ => ff_args.extend(["-c:a".into(), "libmp3lame".into(), "-q:a".into(), "2".into()]),
    }
    ff_args.push(final_path.to_string_lossy().to_string());

    let ff_out = silent_command(ffmpeg_path)
        .args(&ff_args)
        .output()
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!("No se pudo ejecutar FFmpeg para convertir el audio: {e}")
        })?;

    let _ = std::fs::remove_dir_all(&tmp_dir);

    if !ff_out.status.success() || !final_path.is_file() {
        let stderr = String::from_utf8_lossy(&ff_out.stderr);
        return Err(format!(
            "FFmpeg no pudo convertir el audio descargado: {}",
            stderr.trim()
        ));
    }

    // Etapa 3: inspeccionar con probe_media y registrar en la biblioteca/pista.
    if let Ok(mut st) = progress.lock() {
        st.stage = "Etapa 3/3: Agregando música al proyecto...".into();
        st.fraction = 0.93;
    }

    let info = probe_media(ffmpeg_path, &final_path)?;
    let asset_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio")
        .to_string();

    {
        let mut g = state.lock().map_err(|_| "Estado bloqueado".to_string())?;
        g.project.register_media_asset(&info, "audio");
        if opts.auto_add {
            g.project
                .add_audio_clip(opts.track_idx, info, Some(opts.playhead.max(0.0)));
        }
    }

    Ok((final_path, asset_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_urls_de_youtube() {
        assert!(validate_youtube_url("https://www.youtube.com/watch?v=jNQXAC9IVRw").is_ok());
        assert!(validate_youtube_url("https://youtu.be/jNQXAC9IVRw").is_ok());
        assert!(validate_youtube_url("https://music.youtube.com/watch?v=abc123").is_ok());
        assert!(validate_youtube_url("http://m.youtube.com/watch?v=abc123").is_ok());

        assert!(validate_youtube_url("").is_err());
        assert!(validate_youtube_url("--exec=calc").is_err());
        assert!(validate_youtube_url("https://example.com/watch?v=1").is_err());
        assert!(validate_youtube_url("ftp://youtube.com/watch?v=1").is_err());
        assert!(validate_youtube_url("https://evil-youtube.com/watch?v=1").is_err());
    }

    #[test]
    fn parsea_porcentaje_ytdlp() {
        assert_eq!(
            parse_ytdlp_percent("[download]  42.3% of   3.45MiB at  1.23MiB/s ETA 00:02"),
            Some(42.3)
        );
        assert_eq!(
            parse_ytdlp_percent("[download] 100% of   3.45MiB in 00:01"),
            Some(100.0)
        );
        assert_eq!(parse_ytdlp_percent("[youtube] Extracting URL"), None);
    }

    #[test]
    fn sanitiza_nombres_de_archivo_windows() {
        assert_eq!(sanitize_stem("Mi: Canción / *Test*?"), "Mi_ Canción _ _Test__");
        assert_eq!(sanitize_stem("..."), "youtube_audio");
        assert_eq!(sanitize_stem(&"a".repeat(150)).len(), 90);
    }
}
