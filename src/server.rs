//! Servidor HTTP local (`tiny_http`) que sirve la interfaz HTML `RustMux`,
//! transmite medios locales con soporte HTTP `Range` (`206 Partial Content`)
//! y expone la API REST hacia el motor Rust (FFmpeg, Blur, diálogos nativos).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use crate::export::{can_stream_copy, ExportJob, ExportProgress};
use crate::media::{probe_image, probe_media, MediaInfo};
use crate::model::{
    export_srt, parse_srt, BlurConfig, ExportOptions, MediaAsset, Project, Selection,
};
use crate::tools::{
    default_music_dir, default_ytdlp_install_path, silent_command, ExternalTools,
};
use crate::youtube::{
    download_ytdlp_binary, validate_youtube_url, YoutubeDownloadJob, YoutubeDownloadOptions,
    YoutubeDownloadProgress,
};

/// HTML embebido basado en la interfaz `rustmux_editor_de_video_en_rust.html`.
const INDEX_HTML: &str = include_str!("web/index.html");

/// Estado global compartido entre la ventana nativa y los hilos del servidor HTTP.
pub struct SharedState {
    pub project: Project,
    pub blur_config: BlurConfig,
    pub export_options: ExportOptions,
    pub tools: ExternalTools,
    pub export_job: Option<ExportJob>,
    pub yt_job: Option<YoutubeDownloadJob>,
    pub music_output_dir: PathBuf,
    /// Proxies MP4 temporales generados por FFmpeg para formatos no nativos de WebView2.
    pub proxy_cache: HashMap<u64, PathBuf>,
}

impl SharedState {
    pub fn new(tools: ExternalTools) -> Self {
        Self {
            project: Project::default(),
            blur_config: BlurConfig::default(),
            export_options: ExportOptions::default(),
            tools,
            export_job: None,
            yt_job: None,
            music_output_dir: default_music_dir(),
            proxy_cache: HashMap::new(),
        }
    }

    /// Cancela trabajos activos y elimina los archivos proxy temporales.
    pub fn cleanup(&mut self) {
        if let Some(job) = self.export_job.take() {
            job.cancel();
        }
        if let Some(job) = self.yt_job.take() {
            job.cancel();
        }
        for (_, path) in self.proxy_cache.drain() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Construye la instantánea JSON del estado completo para el frontend.
    pub fn state_json(&self) -> Value {
        let default_cfg = self
            .tools
            .default_blur_cfg_path()
            .map(|p| p.display().to_string());
        json!({
            "project": self.project,
            "blur_config": self.blur_config,
            "export_options": self.export_options,
            "music_output_dir": self.music_output_dir.display().to_string(),
            "tools": {
                "ffmpeg_path": self.tools.ffmpeg_path.as_ref().map(|p| p.display().to_string()),
                "blur_exe_path": self.tools.blur_exe_path.as_ref().map(|p| p.display().to_string()),
                "ytdlp_path": self.tools.ytdlp_path.as_ref().map(|p| p.display().to_string()),
                "has_ffmpeg": self.tools.has_ffmpeg(),
                "has_blur": self.tools.has_blur(),
                "has_ytdlp": self.tools.has_ytdlp(),
                "default_blur_cfg": default_cfg,
            }
        })
    }
}

/// Controlador del servidor HTTP local en ejecución.
pub struct ServerHandle {
    #[allow(dead_code)]
    pub port: u16,
    pub url: String,
    shutdown: Arc<AtomicBool>,
}

impl ServerHandle {
    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Inicia el servidor HTTP local en `127.0.0.1:0` (puerto aleatorio libre).
pub fn start_server(state: Arc<Mutex<SharedState>>) -> Result<ServerHandle, String> {
    let server = Server::http("127.0.0.1:0")
        .map_err(|e| format!("No se pudo iniciar el servidor local HTTP: {e}"))?;
    let port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .ok_or_else(|| "No se pudo obtener el puerto del servidor local.".to_string())?;
    let url = format!("http://127.0.0.1:{port}/");
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);

    std::thread::spawn(move || {
        while !shutdown_clone.load(Ordering::Relaxed) {
            match server.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(req)) => {
                    let st = Arc::clone(&state);
                    // Cada solicitud se atiende en un hilo propio para no bloquear streaming ni diálogos rfd.
                    std::thread::spawn(move || handle_request(req, st));
                }
                Ok(None) => continue,
                Err(_) => break,
            }
        }
    });

    Ok(ServerHandle {
        port,
        url,
        shutdown,
    })
}

/// Importa una lista de rutas locales (usado tanto por el diálogo nativo como por Drag & Drop).
pub fn import_paths_into_state(
    state: &Arc<Mutex<SharedState>>,
    paths: &[PathBuf],
    auto_add: bool,
    track_idx: Option<usize>,
    playhead: f64,
) -> Result<(Vec<MediaAsset>, Vec<String>), String> {
    let ffmpeg = {
        let g = state.lock().map_err(|_| "Estado bloqueado".to_string())?;
        g.tools.ffmpeg_path.clone()
    };

    let mut imported_assets: Vec<MediaAsset> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for path in paths {
        if !path.is_file() {
            warnings.push(format!("Archivo no encontrado: {}", path.display()));
            continue;
        }
        let kind = classify_media_kind(path);
        match kind {
            Some("image") => match probe_image(path) {
                Ok(dims) => {
                    let mut g = state.lock().map_err(|_| "Estado bloqueado".to_string())?;
                    let asset = g.project.register_image_asset(path.clone(), dims);
                    if auto_add {
                        let tidx = track_idx.unwrap_or(0);
                        let dur = if g.project.total_duration() > 0.5 {
                            (g.project.total_duration() - playhead).clamp(1.0, 6.0)
                        } else {
                            5.0
                        };
                        g.project
                            .add_image_overlay(tidx, path.clone(), dims, playhead, dur);
                    }
                    imported_assets.push(asset);
                }
                Err(e) => warnings.push(e),
            },
            Some("video") | Some("audio") => {
                let Some(ref ff) = ffmpeg else {
                    warnings.push("No se encontró FFmpeg para inspeccionar el archivo.".into());
                    continue;
                };
                match probe_media(ff, path) {
                    Ok(info) => {
                        let actual_kind = if info.has_video && kind == Some("video") {
                            "video"
                        } else if info.has_audio {
                            "audio"
                        } else if info.has_video {
                            "video"
                        } else {
                            warnings.push(format!(
                                "No se detectaron pistas multimedia en {}",
                                path.display()
                            ));
                            continue;
                        };
                        let mut g = state.lock().map_err(|_| "Estado bloqueado".to_string())?;
                        let asset = g.project.register_media_asset(&info, actual_kind);
                        if auto_add {
                            if actual_kind == "video" {
                                g.project
                                    .add_video_clip(track_idx.unwrap_or(0), info, None);
                            } else {
                                g.project
                                    .add_audio_clip(track_idx.unwrap_or(0), info, Some(playhead));
                            }
                        }
                        imported_assets.push(asset);
                    }
                    Err(e) => warnings.push(e),
                }
            }
            _ => warnings.push(format!("Formato no soportado: {}", path.display())),
        }
    }

    Ok((imported_assets, warnings))
}

fn classify_media_kind(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_lowercase();
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "wmv" | "m4v" | "ts" | "mpg" | "mpeg" => {
            Some("video")
        }
        "mp3" | "wav" | "aac" | "flac" | "ogg" | "m4a" | "opus" | "wma" => Some("audio"),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" => Some("image"),
        _ => None,
    }
}

fn handle_request(mut req: Request, state: Arc<Mutex<SharedState>>) {
    let method = req.method().clone();
    let raw_url = req.url().to_string();
    let (path, query) = match raw_url.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (raw_url, String::new()),
    };

    // Streaming de medios locales con Range.
    if method == Method::Get && path.starts_with("/media/stream/") {
        let id_str = path.trim_start_matches("/media/stream/");
        let Ok(asset_id) = id_str.parse::<u64>() else {
            let _ = req.respond(json_response(
                StatusCode(400),
                json!({ "error": "ID de recurso inválido" }),
            ));
            return;
        };
        let use_proxy = query.contains("proxy=1");
        serve_media_stream(req, &state, asset_id, use_proxy);
        return;
    }

    // Generación/consulta de proxy MP4 para formatos no nativos de WebView2.
    if method == Method::Get && path.starts_with("/api/preview-proxy/") {
        let id_str = path.trim_start_matches("/api/preview-proxy/");
        let Ok(asset_id) = id_str.parse::<u64>() else {
            let _ = req.respond(json_response(
                StatusCode(400),
                json!({ "error": "ID de recurso inválido" }),
            ));
            return;
        };
        let resp = match ensure_preview_proxy(&state, asset_id) {
            Ok(proxy_url) => json_response(StatusCode(200), json!({ "url": proxy_url })),
            Err(err) => json_response(StatusCode(500), json!({ "error": err })),
        };
        let _ = req.respond(resp);
        return;
    }

    match (method, path.as_str()) {
        (Method::Get, "/") | (Method::Get, "/index.html") => {
            let header = Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap();
            let resp = Response::from_string(INDEX_HTML)
                .with_status_code(StatusCode(200))
                .with_header(header);
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/state") => {
            let payload = state
                .lock()
                .map(|g| g.state_json())
                .unwrap_or_else(|_| json!({ "error": "Estado bloqueado" }));
            let _ = req.respond(json_response(StatusCode(200), payload));
        }
        (Method::Post, "/api/project/sync") => {
            let body = read_body(&mut req);
            let resp = handle_sync(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/new") => {
            let resp = if let Ok(mut g) = state.lock() {
                g.cleanup();
                g.project = Project::default();
                g.export_options = ExportOptions::default();
                json_response(StatusCode(200), g.state_json())
            } else {
                json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }))
            };
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/import") => {
            let body = read_body(&mut req);
            let resp = handle_dialog_import(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/import-paths") => {
            let body = read_body(&mut req);
            let resp = handle_import_paths_api(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/add-from-library") => {
            let body = read_body(&mut req);
            let resp = handle_add_from_library(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/add-track") => {
            let body = read_body(&mut req);
            let resp = handle_add_track(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/remove-track") => {
            let body = read_body(&mut req);
            let resp = handle_remove_track(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/split") => {
            let body = read_body(&mut req);
            let resp = handle_split(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/keep-ab") => {
            let body = read_body(&mut req);
            let resp = handle_ab_op(&state, &body, true);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/project/delete-ab") => {
            let body = read_body(&mut req);
            let resp = handle_ab_op(&state, &body, false);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/open-project") => {
            let resp = handle_open_project(&state);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/save-project") => {
            let body = read_body(&mut req);
            let resp = handle_save_project(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/import-srt") => {
            let resp = handle_import_srt(&state);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/export-srt") => {
            let body = read_body(&mut req);
            let resp = handle_export_srt(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/save-output") => {
            let body = read_body(&mut req);
            let resp = handle_save_output(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/dialog/pick-tool") => {
            let body = read_body(&mut req);
            let resp = handle_pick_tool(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/tools/redetect") => {
            let resp = if let Ok(mut g) = state.lock() {
                g.tools = ExternalTools::discover();
                json_response(StatusCode(200), g.state_json())
            } else {
                json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }))
            };
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/blur/load-default-cfg") => {
            let resp = handle_load_default_blur_cfg(&state);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/export/check-copy") => {
            let body = read_body(&mut req);
            let resp = handle_check_copy(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/export/start") => {
            let body = read_body(&mut req);
            let resp = handle_export_start(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/export/status") => {
            let snap: Option<ExportProgress> = state
                .lock()
                .ok()
                .and_then(|g| g.export_job.as_ref().map(|j| j.snapshot()));
            let payload = match snap {
                Some(p) => json!({
                    "active": true,
                    "stage": p.stage,
                    "fraction": p.fraction,
                    "logs": p.logs,
                    "finished": p.finished,
                    "error": p.error,
                    "output_path": p.output_path.map(|x| x.display().to_string()),
                }),
                None => json!({ "active": false }),
            };
            let _ = req.respond(json_response(StatusCode(200), payload));
        }
        (Method::Post, "/api/export/cancel") => {
            if let Ok(g) = state.lock() {
                if let Some(ref job) = g.export_job {
                    job.cancel();
                }
            }
            let _ = req.respond(json_response(StatusCode(200), json!({ "ok": true })));
        }
        (Method::Post, "/api/youtube/start") => {
            let body = read_body(&mut req);
            let resp = handle_youtube_start(&state, &body);
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/youtube/status") => {
            let resp = handle_youtube_status(&state);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/youtube/cancel") => {
            if let Ok(g) = state.lock() {
                if let Some(ref job) = g.yt_job {
                    job.cancel();
                }
            }
            let _ = req.respond(json_response(StatusCode(200), json!({ "ok": true })));
        }
        (Method::Post, "/api/youtube/pick-folder") => {
            let resp = handle_youtube_pick_folder(&state);
            let _ = req.respond(resp);
        }
        (Method::Post, "/api/youtube/install-ytdlp") => {
            let resp = handle_youtube_install_ytdlp(&state);
            let _ = req.respond(resp);
        }
        _ => {
            let _ = req.respond(json_response(
                StatusCode(404),
                json!({ "error": "Ruta no encontrada" }),
            ));
        }
    }
}

fn read_body(req: &mut Request) -> String {
    let mut s = String::new();
    let _ = req.as_reader().read_to_string(&mut s);
    s
}

fn json_response(status: StatusCode, val: Value) -> Response<std::io::Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    let header = Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap();
    let nocache = Header::from_bytes("Cache-Control", "no-store").unwrap();
    Response::from_data(bytes)
        .with_status_code(status)
        .with_header(header)
        .with_header(nocache)
}

/// Parsea una cabecera HTTP `Range: bytes=inicio-fin` devolviendo `(inicio, fin)` inclusivo.
pub fn parse_byte_range(header_value: &str, file_size: u64) -> Option<(u64, u64)> {
    if file_size == 0 {
        return None;
    }
    let spec = header_value.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;

    if start_str.is_empty() {
        // Rango sufijo: `bytes=-N`
        let suffix: u64 = end_str.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = file_size.saturating_sub(suffix);
        return Some((start, file_size - 1));
    }

    let start: u64 = start_str.trim().parse().ok()?;
    if start >= file_size {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        file_size - 1
    } else {
        end_str.trim().parse::<u64>().ok()?.min(file_size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

fn serve_media_stream(
    req: Request,
    state: &Arc<Mutex<SharedState>>,
    asset_id: u64,
    use_proxy: bool,
) {
    let file_path = {
        let Ok(g) = state.lock() else {
            let _ = req.respond(json_response(
                StatusCode(500),
                json!({ "error": "Estado bloqueado" }),
            ));
            return;
        };
        if use_proxy {
            g.proxy_cache.get(&asset_id).cloned()
        } else {
            g.project.asset_path_by_id(asset_id)
        }
    };

    let Some(path) = file_path else {
        let _ = req.respond(json_response(
            StatusCode(404),
            json!({ "error": "Recurso multimedia no registrado" }),
        ));
        return;
    };

    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            let _ = req.respond(json_response(
                StatusCode(404),
                json!({ "error": format!("No se pudo abrir {}: {e}", path.display()) }),
            ));
            return;
        }
    };

    let file_size = match file.metadata() {
        Ok(m) => m.len(),
        Err(e) => {
            let _ = req.respond(json_response(
                StatusCode(500),
                json!({ "error": format!("Error leyendo metadatos: {e}") }),
            ));
            return;
        }
    };

    let mime = mime_for_path(&path);
    let range_header = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_string());

    if let Some(range_raw) = range_header {
        if let Some((start, end)) = parse_byte_range(&range_raw, file_size) {
            let len = end - start + 1;
            if file.seek(SeekFrom::Start(start)).is_err() {
                let _ = req.respond(Response::empty(StatusCode(500)));
                return;
            }
            let limited = file.take(len);
            let resp = Response::new(
                StatusCode(206),
                vec![
                    Header::from_bytes("Content-Type", mime).unwrap(),
                    Header::from_bytes("Accept-Ranges", "bytes").unwrap(),
                    Header::from_bytes("Content-Range", format!("bytes {start}-{end}/{file_size}"))
                        .unwrap(),
                ],
                limited,
                Some(len as usize),
                None,
            );
            let _ = req.respond(resp);
            return;
        } else {
            let resp = Response::empty(StatusCode(416)).with_header(
                Header::from_bytes("Content-Range", format!("bytes */{file_size}")).unwrap(),
            );
            let _ = req.respond(resp);
            return;
        }
    }

    let resp = Response::new(
        StatusCode(200),
        vec![
            Header::from_bytes("Content-Type", mime).unwrap(),
            Header::from_bytes("Accept-Ranges", "bytes").unwrap(),
        ],
        file,
        Some(file_size as usize),
        None,
    );
    let _ = req.respond(resp);
}

fn ensure_preview_proxy(state: &Arc<Mutex<SharedState>>, asset_id: u64) -> Result<String, String> {
    let (src_path, ffmpeg_path) = {
        let g = state.lock().map_err(|_| "Estado bloqueado".to_string())?;
        if let Some(existing) = g.proxy_cache.get(&asset_id) {
            if existing.is_file() {
                return Ok(format!("/media/stream/{asset_id}?proxy=1"));
            }
        }
        let src = g
            .project
            .asset_path_by_id(asset_id)
            .ok_or_else(|| "Recurso no encontrado en la biblioteca.".to_string())?;
        let ff = g
            .tools
            .ffmpeg_path
            .clone()
            .ok_or_else(|| "No se encontró FFmpeg para generar proxy.".to_string())?;
        (src, ff)
    };

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let proxy_path =
        std::env::temp_dir().join(format!("rustmux_proxy_{}_{}_{ts}.mp4", std::process::id(), asset_id));

    let status = silent_command(&ffmpeg_path)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &src_path.to_string_lossy(),
            "-vf",
            "scale='min(1280,iw)':-2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "24",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-movflags",
            "+faststart",
            &proxy_path.to_string_lossy(),
        ])
        .status()
        .map_err(|e| format!("Error ejecutando FFmpeg para proxy: {e}"))?;

    if !status.success() || !proxy_path.is_file() {
        return Err("FFmpeg no pudo generar un proxy reproducible para este video.".into());
    }

    if let Ok(mut g) = state.lock() {
        g.proxy_cache.insert(asset_id, proxy_path);
    }
    Ok(format!("/media/stream/{asset_id}?proxy=1"))
}

#[derive(Deserialize)]
struct SyncPayload {
    project: Option<Project>,
    blur_config: Option<BlurConfig>,
    export_options: Option<ExportOptions>,
}

fn apply_sync_payload(g: &mut SharedState, payload: SyncPayload) {
    if let Some(mut proj) = payload.project {
        // Preservar rutas físicas de media_library registradas por el backend en caso de faltar.
        for asset in &g.project.media_library {
            if !proj.media_library.iter().any(|a| a.id == asset.id) {
                proj.media_library.push(asset.clone());
            }
        }
        proj.ensure_next_id();
        g.project = proj;
    }
    if let Some(mut blur) = payload.blur_config {
        if blur.custom_cfg_path.is_none() {
            blur.custom_cfg_path = g.blur_config.custom_cfg_path.clone();
        }
        g.blur_config = blur;
    }
    if let Some(opts) = payload.export_options {
        g.export_options = opts;
    }
}

fn handle_sync(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let payload: SyncPayload = match serde_json::from_str(body) {
        Ok(p) => p,
        Err(e) => {
            return json_response(StatusCode(400), json!({ "error": format!("JSON inválido: {e}") }))
        }
    };
    if let Ok(mut g) = state.lock() {
        apply_sync_payload(&mut g, payload);
        json_response(StatusCode(200), json!({ "ok": true }))
    } else {
        json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }))
    }
}

#[derive(Deserialize)]
struct ImportDialogReq {
    kind: String,
    #[serde(default)]
    auto_add: bool,
    track_idx: Option<usize>,
    #[serde(default)]
    playhead: f64,
}

fn handle_dialog_import(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let req: ImportDialogReq = serde_json::from_str(body).unwrap_or(ImportDialogReq {
        kind: "video".into(),
        auto_add: true,
        track_idx: Some(0),
        playhead: 0.0,
    });

    let files = match req.kind.as_str() {
        "audio" => rfd::FileDialog::new()
            .set_title("Agregar archivo(s) de audio")
            .add_filter(
                "Audio",
                &["mp3", "wav", "aac", "flac", "ogg", "m4a", "opus", "wma"],
            )
            .pick_files(),
        "image" => rfd::FileDialog::new()
            .set_title("Agregar imagen(es) para sobreponer")
            .add_filter("Imágenes", &["png", "jpg", "jpeg", "bmp", "gif", "webp"])
            .pick_files(),
        _ => rfd::FileDialog::new()
            .set_title("Agregar video(s)")
            .add_filter(
                "Videos",
                &["mp4", "mkv", "avi", "mov", "webm", "flv", "wmv", "m4v", "ts"],
            )
            .pick_files(),
    };

    let Some(paths) = files else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };

    match import_paths_into_state(state, &paths, req.auto_add, req.track_idx, req.playhead) {
        Ok((imported, warnings)) => {
            let st_json = state.lock().map(|g| g.state_json()).unwrap_or(json!({}));
            json_response(
                StatusCode(200),
                json!({
                    "cancelled": false,
                    "imported": imported,
                    "warnings": warnings,
                    "state": st_json
                }),
            )
        }
        Err(e) => json_response(StatusCode(500), json!({ "error": e })),
    }
}

#[derive(Deserialize)]
struct ImportPathsReq {
    paths: Vec<PathBuf>,
    #[serde(default)]
    auto_add: bool,
    #[serde(default)]
    playhead: f64,
}

fn handle_import_paths_api(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<ImportPathsReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    match import_paths_into_state(state, &req.paths, req.auto_add, Some(0), req.playhead) {
        Ok((imported, warnings)) => {
            let st_json = state.lock().map(|g| g.state_json()).unwrap_or(json!({}));
            json_response(
                StatusCode(200),
                json!({ "imported": imported, "warnings": warnings, "state": st_json }),
            )
        }
        Err(e) => json_response(StatusCode(500), json!({ "error": e })),
    }
}

#[derive(Deserialize)]
struct AddFromLibReq {
    asset_id: u64,
    track_idx: Option<usize>,
    #[serde(default)]
    playhead: f64,
}

fn handle_add_from_library(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<AddFromLibReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    let Some(asset) = g
        .project
        .media_library
        .iter()
        .find(|a| a.id == req.asset_id)
        .cloned()
    else {
        return json_response(StatusCode(404), json!({ "error": "Recurso no encontrado" }));
    };

    let tidx = req.track_idx.unwrap_or(0);
    let selected_id = match asset.kind.as_str() {
        "video" => {
            let info = MediaInfo {
                path: asset.path,
                duration: asset.duration,
                width: asset.width,
                height: asset.height,
                fps: asset.fps,
                has_video: true,
                has_audio: asset.has_audio,
            };
            g.project.add_video_clip(tidx, info, None)
        }
        "audio" => {
            let info = MediaInfo {
                path: asset.path,
                duration: asset.duration,
                width: 0,
                height: 0,
                fps: 0.0,
                has_video: false,
                has_audio: true,
            };
            g.project.add_audio_clip(tidx, info, Some(req.playhead))
        }
        "image" => {
            let dur = if g.project.total_duration() > 0.5 {
                (g.project.total_duration() - req.playhead).clamp(1.0, 6.0)
            } else {
                5.0
            };
            g.project
                .add_image_overlay(tidx, asset.path, (asset.width, asset.height), req.playhead, dur)
        }
        _ => return json_response(StatusCode(400), json!({ "error": "Tipo no soportado" })),
    };

    json_response(
        StatusCode(200),
        json!({ "clip_id": selected_id, "kind": asset.kind, "state": g.state_json() }),
    )
}

#[derive(Deserialize)]
struct TrackOpReq {
    kind: String,
    #[serde(default)]
    index: usize,
}

fn handle_add_track(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<TrackOpReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    let idx = match req.kind.as_str() {
        "video" => g.project.add_video_track(),
        "audio" => g.project.add_audio_track(),
        "image" => g.project.add_image_track(),
        _ => return json_response(StatusCode(400), json!({ "error": "Tipo de pista inválido" })),
    };
    json_response(StatusCode(200), json!({ "index": idx, "state": g.state_json() }))
}

fn handle_remove_track(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<TrackOpReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    let ok = match req.kind.as_str() {
        "video" => g.project.remove_video_track(req.index),
        "audio" => g.project.remove_audio_track(req.index),
        "image" => g.project.remove_image_track(req.index),
        _ => false,
    };
    json_response(StatusCode(200), json!({ "removed": ok, "state": g.state_json() }))
}

#[derive(Deserialize)]
struct SplitReq {
    project: Option<Project>,
    kind: String,
    #[serde(default)]
    track_idx: usize,
    clip_id: u64,
    time: f64,
}

fn handle_split(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<SplitReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    if let Some(proj) = req.project {
        apply_sync_payload(
            &mut g,
            SyncPayload {
                project: Some(proj),
                blur_config: None,
                export_options: None,
            },
        );
    }
    let sel = match req.kind.as_str() {
        "video" => Selection::VideoClip {
            track_idx: req.track_idx,
            clip_id: req.clip_id,
        },
        "audio" => Selection::AudioClip {
            track_idx: req.track_idx,
            clip_id: req.clip_id,
        },
        "image" => Selection::ImageOverlay {
            track_idx: req.track_idx,
            clip_id: req.clip_id,
        },
        "subtitle" => Selection::Subtitle {
            sub_id: req.clip_id,
        },
        _ => return json_response(StatusCode(400), json!({ "error": "Tipo de clip inválido" })),
    };

    match g.project.split_clip_at(sel, req.time) {
        Ok(new_sel) => {
            let new_id = match new_sel {
                Selection::VideoClip { clip_id, .. }
                | Selection::AudioClip { clip_id, .. }
                | Selection::ImageOverlay { clip_id, .. } => clip_id,
                Selection::Subtitle { sub_id } => sub_id,
                Selection::None => 0,
            };
            json_response(
                StatusCode(200),
                json!({ "new_clip_id": new_id, "state": g.state_json() }),
            )
        }
        Err(e) => json_response(StatusCode(400), json!({ "error": e })),
    }
}

fn handle_ab_op(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
    keep_only: bool,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    if let Ok(payload) = serde_json::from_str::<SyncPayload>(body) {
        apply_sync_payload(&mut g, payload);
    }
    let res = if keep_only {
        g.project.keep_only_range_ab()
    } else {
        g.project.delete_range_ab(true)
    };
    match res {
        Ok(_) => json_response(StatusCode(200), json!({ "state": g.state_json() })),
        Err(e) => json_response(StatusCode(400), json!({ "error": e })),
    }
}

fn handle_open_project(state: &Arc<Mutex<SharedState>>) -> Response<std::io::Cursor<Vec<u8>>> {
    let file = rfd::FileDialog::new()
        .set_title("Open RustMux Project")
        .add_filter("Proyecto", &["ovproj", "rmux", "json"])
        .pick_file();
    let Some(path) = file else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    match Project::load_from_file(&path) {
        Ok(mut proj) => {
            proj.ensure_clips_in_library();
            proj.ensure_next_id();
            let Ok(mut g) = state.lock() else {
                return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
            };
            g.cleanup();
            g.project = proj;
            json_response(
                StatusCode(200),
                json!({ "cancelled": false, "path": path.display().to_string(), "state": g.state_json() }),
            )
        }
        Err(e) => json_response(StatusCode(400), json!({ "error": e })),
    }
}

fn handle_save_project(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let file = rfd::FileDialog::new()
        .set_title("Save RustMux Project")
        .set_file_name("proyecto.ovproj")
        .add_filter("Proyecto", &["ovproj", "rmux", "json"])
        .save_file();
    let Some(path) = file else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    if let Ok(payload) = serde_json::from_str::<SyncPayload>(body) {
        apply_sync_payload(&mut g, payload);
    }
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        g.project.name = stem.to_string();
    }
    match g.project.save_to_file(&path) {
        Ok(_) => json_response(
            StatusCode(200),
            json!({ "cancelled": false, "path": path.display().to_string(), "state": g.state_json() }),
        ),
        Err(e) => json_response(StatusCode(500), json!({ "error": e })),
    }
}

fn handle_import_srt(state: &Arc<Mutex<SharedState>>) -> Response<std::io::Cursor<Vec<u8>>> {
    let file = rfd::FileDialog::new()
        .set_title("Importar subtítulos SRT")
        .add_filter("Subtítulos SRT", &["srt"])
        .pick_file();
    let Some(path) = file else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => return json_response(StatusCode(400), json!({ "error": format!("No se pudo leer el SRT: {e}") })),
    };
    let items = parse_srt(&content);
    let count = items.len();
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    for it in items {
        g.project.add_subtitle(it.start, it.end, it.text);
    }
    json_response(
        StatusCode(200),
        json!({ "cancelled": false, "count": count, "state": g.state_json() }),
    )
}

fn handle_export_srt(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let file = rfd::FileDialog::new()
        .set_title("Exportar subtítulos SRT")
        .set_file_name("subtitulos.srt")
        .add_filter("Subtítulos SRT", &["srt"])
        .save_file();
    let Some(path) = file else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    if let Ok(payload) = serde_json::from_str::<SyncPayload>(body) {
        apply_sync_payload(&mut g, payload);
    }
    let content = export_srt(&g.project.subtitles, 0.0, None);
    match std::fs::write(&path, content) {
        Ok(_) => json_response(
            StatusCode(200),
            json!({ "cancelled": false, "path": path.display().to_string() }),
        ),
        Err(e) => json_response(StatusCode(500), json!({ "error": format!("No se pudo guardar SRT: {e}") })),
    }
}

#[derive(Deserialize)]
struct SaveOutputReq {
    #[serde(default)]
    container: String,
    #[serde(default)]
    default_name: String,
}

fn handle_save_output(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let req: SaveOutputReq = serde_json::from_str(body).unwrap_or(SaveOutputReq {
        container: "mp4".into(),
        default_name: "rustmux_output.mp4".into(),
    });
    let ext = req.container.trim().trim_start_matches('.').to_lowercase();
    let ext = if ext.is_empty() { "mp4".to_string() } else { ext };
    let fname = if req.default_name.is_empty() {
        format!("rustmux_output.{ext}")
    } else {
        req.default_name
    };
    let file = rfd::FileDialog::new()
        .set_title("Elegir archivo de salida")
        .set_file_name(&fname)
        .add_filter("Video", &["mp4", "mkv", "mov", "webm"])
        .save_file();
    let Some(path) = file else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    if let Ok(mut g) = state.lock() {
        g.export_options.output_path = path.clone();
    }
    json_response(
        StatusCode(200),
        json!({ "cancelled": false, "path": path.display().to_string() }),
    )
}

#[derive(Deserialize)]
struct PickToolReq {
    tool: String,
}

fn handle_pick_tool(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(req) = serde_json::from_str::<PickToolReq>(body) else {
        return json_response(StatusCode(400), json!({ "error": "JSON inválido" }));
    };
    let title = match req.tool.as_str() {
        "ffmpeg" => "Seleccionar ffmpeg.exe",
        "blur" => "Seleccionar blur.exe",
        "ytdlp" => "Seleccionar yt-dlp.exe",
        "blur_cfg" => "Seleccionar archivo .cfg de Blur",
        _ => return json_response(StatusCode(400), json!({ "error": "Herramienta inválida" })),
    };
    let Some(path) = rfd::FileDialog::new().set_title(title).pick_file() else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    match req.tool.as_str() {
        "ffmpeg" => g.tools.ffmpeg_path = Some(path),
        "blur" => g.tools.blur_exe_path = Some(path),
        "ytdlp" => g.tools.ytdlp_path = Some(path),
        "blur_cfg" => {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                let keep = g.blur_config.enabled;
                let mut parsed = BlurConfig::from_cfg_str(&raw, keep);
                parsed.use_custom_cfg_file = true;
                parsed.custom_cfg_path = Some(path);
                g.blur_config = parsed;
            }
        }
        _ => {}
    }
    json_response(StatusCode(200), json!({ "cancelled": false, "state": g.state_json() }))
}

fn handle_load_default_blur_cfg(
    state: &Arc<Mutex<SharedState>>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    let Some(cfg_path) = g.tools.default_blur_cfg_path() else {
        return json_response(
            StatusCode(404),
            json!({ "error": "No se encontró .blur-config.cfg en la carpeta blur/." }),
        );
    };
    match std::fs::read_to_string(&cfg_path) {
        Ok(raw) => {
            let keep = g.blur_config.enabled;
            g.blur_config = BlurConfig::from_cfg_str(&raw, keep);
            json_response(
                StatusCode(200),
                json!({ "path": cfg_path.display().to_string(), "state": g.state_json() }),
            )
        }
        Err(e) => json_response(
            StatusCode(500),
            json!({ "error": format!("Error leyendo {}: {e}", cfg_path.display()) }),
        ),
    }
}

fn handle_check_copy(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(mut g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    if let Ok(payload) = serde_json::from_str::<SyncPayload>(body) {
        apply_sync_payload(&mut g, payload);
    }
    match can_stream_copy(&g.project, &g.export_options, &g.blur_config) {
        Ok(()) => json_response(StatusCode(200), json!({ "allowed": true, "reason": null })),
        Err(reason) => json_response(StatusCode(200), json!({ "allowed": false, "reason": reason })),
    }
}

fn handle_export_start(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let payload: SyncPayload = match serde_json::from_str(body) {
        Ok(p) => p,
        Err(e) => {
            return json_response(StatusCode(400), json!({ "error": format!("JSON inválido: {e}") }))
        }
    };

    let (tools, project, mut opts, blur_cfg) = {
        let Ok(mut g) = state.lock() else {
            return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
        };
        apply_sync_payload(&mut g, payload);
        (
            g.tools.clone(),
            g.project.clone(),
            g.export_options.clone(),
            g.blur_config.clone(),
        )
    };

    // Si aún no eligió ruta de salida, abrir diálogo nativo de guardado.
    if opts.output_path.as_os_str().is_empty() {
        let ext = opts.container.trim().trim_start_matches('.').to_lowercase();
        let ext = if ext.is_empty() { "mp4".to_string() } else { ext };
        let fname = format!("rustmux_output.{ext}");
        let Some(p) = rfd::FileDialog::new()
            .set_title("Guardar video exportado")
            .set_file_name(&fname)
            .add_filter("Video", &["mp4", "mkv", "mov", "webm"])
            .save_file()
        else {
            return json_response(StatusCode(200), json!({ "cancelled": true }));
        };
        opts.output_path = p;
    }

    let job = ExportJob::start(tools, project, opts.clone(), blur_cfg);
    if let Ok(mut g) = state.lock() {
        g.export_options = opts.clone();
        g.export_job = Some(job);
    }

    json_response(
        StatusCode(200),
        json!({ "cancelled": false, "started": true, "output_path": opts.output_path.display().to_string() }),
    )
}

#[derive(Deserialize)]
struct YoutubeStartReq {
    url: String,
    #[serde(default = "default_yt_fmt")]
    format: String,
    output_dir: Option<String>,
    #[serde(default = "default_true")]
    auto_add: bool,
    #[serde(default)]
    track_idx: usize,
    #[serde(default)]
    playhead: f64,
    project: Option<Project>,
}

fn default_yt_fmt() -> String {
    "mp3".to_string()
}

fn default_true() -> bool {
    true
}

fn handle_youtube_start(
    state: &Arc<Mutex<SharedState>>,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let req: YoutubeStartReq = match serde_json::from_str(body) {
        Ok(r) => r,
        Err(e) => {
            return json_response(StatusCode(400), json!({ "error": format!("JSON inválido: {e}") }))
        }
    };

    let url = match validate_youtube_url(&req.url) {
        Ok(u) => u,
        Err(e) => return json_response(StatusCode(400), json!({ "error": e })),
    };

    let (ytdlp, ffmpeg, output_dir) = {
        let Ok(mut g) = state.lock() else {
            return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
        };
        if let Some(proj) = req.project {
            apply_sync_payload(
                &mut g,
                SyncPayload {
                    project: Some(proj),
                    blur_config: None,
                    export_options: None,
                },
            );
        }
        if let Some(ref job) = g.yt_job {
            if !job.snapshot().finished {
                return json_response(
                    StatusCode(409),
                    json!({ "error": "Ya hay una descarga de YouTube en curso." }),
                );
            }
        }
        let Some(ytdlp) = g.tools.ytdlp_path.clone() else {
            return json_response(
                StatusCode(400),
                json!({ "error": "yt-dlp.exe no está instalado. Usa el botón para descargarlo automáticamente." }),
            );
        };
        let Some(ffmpeg) = g.tools.ffmpeg_path.clone() else {
            return json_response(
                StatusCode(400),
                json!({ "error": "No se encontró ffmpeg.exe para convertir el audio." }),
            );
        };
        let out_dir = req
            .output_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| g.music_output_dir.clone());
        g.music_output_dir = out_dir.clone();
        (ytdlp, ffmpeg, out_dir)
    };

    let opts = YoutubeDownloadOptions {
        url,
        format: req.format,
        output_dir,
        auto_add: req.auto_add,
        track_idx: req.track_idx,
        playhead: req.playhead,
    };

    let job = YoutubeDownloadJob::start(Arc::clone(state), ytdlp, ffmpeg, opts);
    if let Ok(mut g) = state.lock() {
        g.yt_job = Some(job);
    }
    json_response(StatusCode(200), json!({ "started": true }))
}

fn handle_youtube_status(state: &Arc<Mutex<SharedState>>) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(g) = state.lock() else {
        return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
    };
    let snap: Option<YoutubeDownloadProgress> = g.yt_job.as_ref().map(|j| j.snapshot());
    let payload = match snap {
        Some(p) => {
            let mut val = json!({
                "active": true,
                "stage": p.stage,
                "fraction": p.fraction,
                "logs": p.logs,
                "finished": p.finished,
                "error": p.error,
                "saved_path": p.saved_path,
                "asset_name": p.asset_name,
            });
            if p.finished && p.error.is_none() {
                val["state"] = g.state_json();
            }
            val
        }
        None => json!({ "active": false }),
    };
    json_response(StatusCode(200), payload)
}

fn handle_youtube_pick_folder(
    state: &Arc<Mutex<SharedState>>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Some(folder) = rfd::FileDialog::new()
        .set_title("Elegir carpeta para guardar música de YouTube")
        .pick_folder()
    else {
        return json_response(StatusCode(200), json!({ "cancelled": true }));
    };
    if let Ok(mut g) = state.lock() {
        g.music_output_dir = folder.clone();
    }
    json_response(
        StatusCode(200),
        json!({ "cancelled": false, "path": folder.display().to_string() }),
    )
}

fn handle_youtube_install_ytdlp(
    state: &Arc<Mutex<SharedState>>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let dest = default_ytdlp_install_path();
    match download_ytdlp_binary(&dest) {
        Ok(path) => {
            let Ok(mut g) = state.lock() else {
                return json_response(StatusCode(500), json!({ "error": "Estado bloqueado" }));
            };
            g.tools.ytdlp_path = Some(path.clone());
            json_response(
                StatusCode(200),
                json!({ "path": path.display().to_string(), "state": g.state_json() }),
            )
        }
        Err(e) => json_response(StatusCode(500), json!({ "error": e })),
    }
}

/// Struct auxiliar solo para mantener compatibilidad en respuestas JSON de error si hace falta.
#[derive(Serialize)]
#[allow(dead_code)]
struct ApiError {
    error: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;

    #[test]
    fn parsea_cabeceras_http_range() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=100-", 1000), Some((100, 999)));
        assert_eq!(parse_byte_range("bytes=-50", 1000), Some((950, 999)));
        assert_eq!(parse_byte_range("bytes=500-5000", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=1500-2000", 1000), None);
        assert_eq!(parse_byte_range("bytes=200-100", 1000), None);
        assert_eq!(parse_byte_range("items=0-10", 1000), None);
    }

    #[test]
    fn servidor_sirve_html_estado_y_streaming_range_206() {
        let tmp_file = std::env::temp_dir().join(format!("rustmux_srv_test_{}.bin", std::process::id()));
        let contenido: Vec<u8> = (0..64).collect();
        std::fs::write(&tmp_file, &contenido).unwrap();

        let mut st = SharedState::new(ExternalTools::discover());
        let info = MediaInfo {
            path: tmp_file.clone(),
            duration: 1.0,
            width: 320,
            height: 240,
            fps: 30.0,
            has_video: true,
            has_audio: false,
        };
        let asset = st.project.register_media_asset(&info, "video");
        let shared = Arc::new(Mutex::new(st));
        let handle = start_server(shared).unwrap();

        // 1. GET /
        let mut s1 = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        s1.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).unwrap();
        assert!(r1.starts_with("HTTP/1.1 200"));
        assert!(r1.contains("RustMux"));

        // 2. GET /api/state
        let mut s2 = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        s2.write_all(b"GET /api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).unwrap();
        assert!(r2.starts_with("HTTP/1.1 200"));
        assert!(r2.contains("\"media_library\""));

        // 3. GET /media/stream/<id> con Range: bytes=0-15
        let mut s3 = TcpStream::connect(("127.0.0.1", handle.port)).unwrap();
        let req = format!(
            "GET /media/stream/{} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-15\r\nConnection: close\r\n\r\n",
            asset.id
        );
        s3.write_all(req.as_bytes()).unwrap();
        let mut r3 = Vec::new();
        s3.read_to_end(&mut r3).unwrap();
        let sep = r3.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = String::from_utf8_lossy(&r3[..sep]);
        let body = &r3[sep + 4..];
        assert!(headers.contains("206 Partial Content"), "Headers: {headers}");
        assert!(headers.contains("bytes 0-15/64"), "Headers: {headers}");
        assert_eq!(body, &contenido[0..16]);

        handle.stop();
        let _ = std::fs::remove_file(tmp_file);
    }
}
