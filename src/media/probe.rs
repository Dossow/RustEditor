//! Inspección de metadatos multimedia usando `ffmpeg -i` (sin depender de `ffprobe`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::tools::silent_command;

/// Información básica extraída de un archivo de video o audio.
#[derive(Debug, Clone)]
pub struct MediaInfo {
    /// Ruta completa al archivo en disco.
    pub path: PathBuf,
    /// Duración total en segundos.
    pub duration: f64,
    /// Ancho del video en píxeles (0 si no tiene video).
    pub width: u32,
    /// Alto del video en píxeles (0 si no tiene video).
    pub height: u32,
    /// Cuadros por segundo detectados (0.0 si no tiene video).
    pub fps: f64,
    /// Indica si el archivo contiene pista de video.
    pub has_video: bool,
    /// Indica si el archivo contiene pista de audio.
    pub has_audio: bool,
}

/// Inspecciona un archivo de video o audio ejecutando `ffmpeg -hide_banner -i <archivo>`.
pub fn probe_media(ffmpeg: &Path, path: &Path) -> Result<MediaInfo, String> {
    if !path.is_file() {
        return Err(format!("El archivo no existe: {}", path.display()));
    }

    let output = silent_command(ffmpeg)
        .arg("-hide_banner")
        .arg("-i")
        .arg(path)
        .output()
        .map_err(|e| format!("No se pudo ejecutar FFmpeg para inspeccionar el archivo: {e}"))?;

    // FFmpeg escribe los metadatos en stderr y suele devolver código 1 al no especificar salida.
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_ffmpeg_probe_output(&stderr, path)
}

/// Parsea la salida de `ffmpeg -i` para obtener duración, resolución, FPS y flujos disponibles.
pub fn parse_ffmpeg_probe_output(output: &str, path: &Path) -> Result<MediaInfo, String> {
    static RE_DURATION: OnceLock<Regex> = OnceLock::new();
    static RE_VIDEO_LINE: OnceLock<Regex> = OnceLock::new();
    static RE_AUDIO_LINE: OnceLock<Regex> = OnceLock::new();
    static RE_RESOLUTION: OnceLock<Regex> = OnceLock::new();
    static RE_FPS: OnceLock<Regex> = OnceLock::new();
    static RE_TBR: OnceLock<Regex> = OnceLock::new();

    let re_duration =
        RE_DURATION.get_or_init(|| Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").unwrap());
    let re_video = RE_VIDEO_LINE.get_or_init(|| Regex::new(r"Stream\s+#\d+:\d+.*Video:").unwrap());
    let re_audio = RE_AUDIO_LINE.get_or_init(|| Regex::new(r"Stream\s+#\d+:\d+.*Audio:").unwrap());
    // Se exige coma o espacio antes de WxH para no confundir valores hexadecimales `0x...`.
    let re_res =
        RE_RESOLUTION.get_or_init(|| Regex::new(r"[,\s](\d{2,5})x(\d{2,5})(?:[\s,\[])").unwrap());
    let re_fps = RE_FPS.get_or_init(|| Regex::new(r"(\d+(?:\.\d+)?)\s+fps").unwrap());
    let re_tbr = RE_TBR.get_or_init(|| Regex::new(r"(\d+(?:\.\d+)?)\s+tbr").unwrap());

    let duration = re_duration
        .captures(output)
        .map(|cap| {
            let h: f64 = cap[1].parse().unwrap_or(0.0);
            let m: f64 = cap[2].parse().unwrap_or(0.0);
            let s: f64 = cap[3].parse().unwrap_or(0.0);
            h * 3600.0 + m * 60.0 + s
        })
        .unwrap_or(0.0);

    let mut has_video = false;
    let mut has_audio = false;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut fps = 0.0f64;

    for line in output.lines() {
        if !has_video && re_video.is_match(line) {
            has_video = true;
            if let Some(cap) = re_res.captures(line) {
                width = cap[1].parse().unwrap_or(0);
                height = cap[2].parse().unwrap_or(0);
            }
            if let Some(cap) = re_fps.captures(line) {
                fps = cap[1].parse().unwrap_or(0.0);
            } else if let Some(cap) = re_tbr.captures(line) {
                fps = cap[1].parse().unwrap_or(0.0);
            }
            if fps <= 0.0 {
                fps = 30.0;
            }
        }
        if !has_audio && re_audio.is_match(line) {
            has_audio = true;
        }
    }

    if !has_video && !has_audio {
        return Err(format!(
            "No se detectaron pistas de video ni audio en {}",
            path.display()
        ));
    }

    Ok(MediaInfo {
        path: path.to_path_buf(),
        duration: duration.max(0.0),
        width,
        height,
        fps,
        has_video,
        has_audio,
    })
}

/// Obtiene las dimensiones (ancho, alto) de una imagen usando el crate `image`.
pub fn probe_image(path: &Path) -> Result<(u32, u32), String> {
    if !path.is_file() {
        return Err(format!("La imagen no existe: {}", path.display()));
    }
    image::image_dimensions(path)
        .map_err(|e| format!("No se pudo leer la imagen {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_video_con_audio_y_fps_decimal() {
        let salida = r#"
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'demo.mp4':
  Duration: 00:01:23.45, start: 0.000000, bitrate: 4512 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709), 1920x1080 [SAR 1:1 DAR 16:9], 4380 kb/s, 59.94 fps, 60 tbr, 60k tbn
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s
"#;
        let info = parse_ffmpeg_probe_output(salida, Path::new("demo.mp4")).unwrap();
        assert!(info.has_video);
        assert!(info.has_audio);
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.fps - 59.94).abs() < 0.01);
        assert!((info.duration - 83.45).abs() < 0.01);
    }

    #[test]
    fn parsea_video_sin_audio_usando_tbr() {
        let salida = r#"
  Duration: 00:00:05.00, start: 0.000000, bitrate: 1200 kb/s
  Stream #0:0(und): Video: h264, yuv420p, 1280x720, 24 tbr, 24k tbn
"#;
        let info = parse_ffmpeg_probe_output(salida, Path::new("mudo.mp4")).unwrap();
        assert!(info.has_video);
        assert!(!info.has_audio);
        assert_eq!(info.width, 1280);
        assert_eq!(info.height, 720);
        assert!((info.fps - 24.0).abs() < 0.01);
    }

    #[test]
    fn parsea_archivo_solo_audio() {
        let salida = r#"
  Duration: 00:02:10.25, start: 0.000000, bitrate: 192 kb/s
  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 192 kb/s
"#;
        let info = parse_ffmpeg_probe_output(salida, Path::new("musica.mp3")).unwrap();
        assert!(!info.has_video);
        assert!(info.has_audio);
        assert_eq!(info.width, 0);
        assert!((info.duration - 130.25).abs() < 0.01);
    }
}
