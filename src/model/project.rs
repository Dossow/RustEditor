//! Modelo multipista del proyecto, clips, marcadores A-B y operaciones de edición.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::media::MediaInfo;

/// Redondea una dimensión a un número par (mínimo 2), requerido por `yuv420p` / H.264.
pub fn make_even(n: u32) -> u32 {
    let clamped = n.max(2);
    if clamped % 2 == 0 {
        clamped
    } else {
        clamped - 1
    }
}

/// Formatea un tiempo en segundos como `HH:MM:SS.mmm`.
#[allow(dead_code)]
pub fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let total_ms = (s * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_sec = total_ms / 1000;
    let sec = total_sec % 60;
    let total_min = total_sec / 60;
    let min = total_min % 60;
    let hr = total_min / 60;
    format!("{hr:02}:{min:02}:{sec:02}.{ms:03}")
}

/// Elemento seleccionado actualmente en la línea de tiempo o inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    VideoClip { track_idx: usize, clip_id: u64 },
    AudioClip { track_idx: usize, clip_id: u64 },
    ImageOverlay { track_idx: usize, clip_id: u64 },
    Subtitle { sub_id: u64 },
}

/// Modo de fusión / mezcla para composición de capas de video e imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Addition,
    Lighten,
    Darken,
    Difference,
    SoftLight,
}

impl BlendMode {
    /// Nombre del modo de fusión usado por el filtro `blend` de FFmpeg.
    pub fn ffmpeg_mode(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::Addition => "addition",
            Self::Lighten => "lighten",
            Self::Darken => "darken",
            Self::Difference => "difference",
            Self::SoftLight => "softlight",
        }
    }
}

/// Configuración opcional de Chroma Key (pantalla verde / eliminación de color) por capa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChromaKeyConfig {
    pub enabled: bool,
    /// Color clave en formato hexadecimal `#RRGGBB`.
    pub color: String,
    /// Similitud de color (`0.01..=0.5`).
    pub similarity: f32,
    /// Suavizado de bordes (`0.0..=0.5`).
    pub blend: f32,
}

impl Default for ChromaKeyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            color: "#00ff00".to_string(),
            similarity: 0.18,
            blend: 0.06,
        }
    }
}

impl ChromaKeyConfig {
    /// Devuelve el color clave validado en formato `0xRRGGBB` para FFmpeg `colorkey`.
    pub fn ffmpeg_hex(&self) -> String {
        let trimmed = self.color.trim().trim_start_matches('#');
        if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            format!("0x{}", trimmed.to_ascii_lowercase())
        } else {
            "0x00ff00".to_string()
        }
    }
}

/// Preset creativo global de imagen (filtro rápido de un clic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CreativePreset {
    #[default]
    None,
    BlackAndWhite,
    Sepia,
    Cinematic,
    Cool,
    Warm,
    Negative,
    EdgeDetect,
}

/// Efectos de imagen globales del proyecto (100 % opcionales, neutros por defecto).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageEffects {
    pub enabled: bool,
    /// Brillo (`-0.5..=0.5`, neutro `0.0`).
    pub brightness: f32,
    /// Contraste (`0.5..=2.0`, neutro `1.0`).
    pub contrast: f32,
    /// Saturación (`0.0..=2.5`, neutro `1.0`).
    pub saturation: f32,
    /// Matiz en grados (`-180.0..=180.0`, neutro `0.0`).
    pub hue: f32,
    /// Gamma (`0.5..=2.0`, neutro `1.0`).
    pub gamma: f32,
    /// Temperatura de color (`-1.0` frío .. `1.0` cálido, neutro `0.0`).
    pub temperature: f32,
    /// Filtro creativo rápido.
    #[serde(default)]
    pub preset: CreativePreset,
    /// Desenfoque gaussiano (`0.0..=20.0`, sigma en píxeles).
    pub gaussian_blur: f32,
    /// Intensidad de viñeta cinematográfica (`0.0..=1.0`).
    pub vignette: f32,
    /// Volteo horizontal global.
    pub flip_h: bool,
    /// Volteo vertical global.
    pub flip_v: bool,
    /// Rotación global en grados (`0`, `90`, `180`, `270`).
    pub rotation: u16,
    /// Duración de fundido de entrada en segundos (`0.0..=10.0`).
    pub fade_in: f32,
    /// Duración de fundido de salida en segundos (`0.0..=10.0`).
    pub fade_out: f32,
}

impl Default for ImageEffects {
    fn default() -> Self {
        Self {
            enabled: false,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            hue: 0.0,
            gamma: 1.0,
            temperature: 0.0,
            preset: CreativePreset::None,
            gaussian_blur: 0.0,
            vignette: 0.0,
            flip_h: false,
            flip_v: false,
            rotation: 0,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }
}

impl ImageEffects {
    /// Indica si hay al menos un efecto global activo y distinto de su valor neutro.
    pub fn is_active(&self) -> bool {
        if !self.enabled {
            return false;
        }
        self.brightness.abs() > 0.005
            || (self.contrast - 1.0).abs() > 0.005
            || (self.saturation - 1.0).abs() > 0.005
            || self.hue.abs() > 0.5
            || (self.gamma - 1.0).abs() > 0.005
            || self.temperature.abs() > 0.005
            || self.preset != CreativePreset::None
            || self.gaussian_blur > 0.05
            || self.vignette > 0.005
            || self.flip_h
            || self.flip_v
            || (self.rotation % 360) != 0
            || self.fade_in > 0.005
            || self.fade_out > 0.005
    }
}

/// Clip de video ubicado en una pista de video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoClip {
    pub id: u64,
    pub path: PathBuf,
    pub label: String,
    /// Posición de inicio en la línea de tiempo (segundos).
    pub timeline_start: f64,
    /// Punto de recorte inicial dentro del archivo fuente (segundos).
    pub trim_in: f64,
    /// Punto de recorte final dentro del archivo fuente (segundos).
    pub trim_out: f64,
    /// Duración total del archivo fuente (segundos).
    pub source_duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub muted: bool,
    pub volume: f32,
    /// Posición X normalizada (0.0..1.0) para modo PiP / composición multipista.
    pub pos_x: f32,
    /// Posición Y normalizada (0.0..1.0) para modo PiP / composición multipista.
    pub pos_y: f32,
    /// Escala relativa al lienzo (1.0 = pantalla completa).
    pub scale: f32,
    /// Opacidad (0.0..1.0).
    pub opacity: f32,
    /// Modo de fusión de la capa de video.
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// Volteo horizontal de la capa.
    #[serde(default)]
    pub flip_h: bool,
    /// Volteo vertical de la capa.
    #[serde(default)]
    pub flip_v: bool,
    /// Rotación de la capa (`0`, `90`, `180`, `270`).
    #[serde(default)]
    pub rotation: u16,
    /// Configuración opcional de Chroma Key.
    #[serde(default)]
    pub chroma_key: ChromaKeyConfig,
}

impl VideoClip {
    /// Duración efectiva del clip en la línea de tiempo.
    pub fn duration(&self) -> f64 {
        (self.trim_out - self.trim_in).max(0.0)
    }

    /// Instante final del clip en la línea de tiempo.
    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.duration()
    }

    /// Indica si el clip tiene composición personalizada (PiP, opacidad, fusión, giro o Chroma Key).
    pub fn has_custom_composition(&self) -> bool {
        (self.scale - 1.0).abs() > 0.01
            || self.pos_x.abs() > 0.001
            || self.pos_y.abs() > 0.001
            || self.opacity < 0.999
            || self.blend_mode != BlendMode::Normal
            || self.flip_h
            || self.flip_v
            || (self.rotation % 360) != 0
            || self.chroma_key.enabled
    }
}

/// Pista de video multipista.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoTrack {
    pub id: u64,
    pub name: String,
    pub muted: bool,
    pub visible: bool,
    pub volume: f32,
    pub clips: Vec<VideoClip>,
}

/// Clip de audio independiente.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: u64,
    pub path: PathBuf,
    pub label: String,
    pub timeline_start: f64,
    pub trim_in: f64,
    pub trim_out: f64,
    pub source_duration: f64,
    pub muted: bool,
    pub volume: f32,
}

impl AudioClip {
    pub fn duration(&self) -> f64 {
        (self.trim_out - self.trim_in).max(0.0)
    }

    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.duration()
    }
}

/// Pista de audio independiente.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrack {
    pub id: u64,
    pub name: String,
    pub muted: bool,
    pub volume: f32,
    pub clips: Vec<AudioClip>,
}

/// Foto o imagen superpuesta sobre el lienzo durante un intervalo de tiempo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageOverlay {
    pub id: u64,
    pub path: PathBuf,
    pub label: String,
    pub timeline_start: f64,
    pub duration: f64,
    /// Posición X normalizada de la esquina superior izquierda (0.0..1.0).
    pub pos_x: f32,
    /// Posición Y normalizada de la esquina superior izquierda (0.0..1.0).
    pub pos_y: f32,
    /// Ancho relativo al ancho del lienzo (0.05..2.0), preservando proporción.
    pub scale: f32,
    /// Opacidad (0.0..1.0).
    pub opacity: f32,
    /// Dimensiones originales de la imagen (si se conocen).
    #[serde(default)]
    pub source_width: u32,
    #[serde(default)]
    pub source_height: u32,
    /// Modo de fusión de la imagen superpuesta.
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// Volteo horizontal de la imagen.
    #[serde(default)]
    pub flip_h: bool,
    /// Volteo vertical de la imagen.
    #[serde(default)]
    pub flip_v: bool,
    /// Rotación de la imagen (`0`, `90`, `180`, `270`).
    #[serde(default)]
    pub rotation: u16,
    /// Configuración opcional de Chroma Key para la imagen.
    #[serde(default)]
    pub chroma_key: ChromaKeyConfig,
}

impl ImageOverlay {
    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.duration.max(0.0)
    }

    /// Calcula las dimensiones renderizadas `(ancho, alto)` dentro de un lienzo dado.
    pub fn rendered_size(&self, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        let target_w = (canvas_w as f32 * self.scale.clamp(0.05, 2.0)).max(8.0);
        let aspect = if self.source_width > 0 && self.source_height > 0 {
            self.source_height as f32 / self.source_width as f32
        } else {
            canvas_h as f32 / canvas_w.max(1) as f32
        };
        let target_h = (target_w * aspect).max(8.0);
        (target_w, target_h)
    }
}

/// Pista de imágenes superpuestas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageTrack {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub clips: Vec<ImageOverlay>,
}

/// Elemento individual de subtítulo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleItem {
    pub id: u64,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Posición vertical de los subtítulos en el lienzo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubtitlePosition {
    Bottom,
    Center,
    Top,
}

#[allow(dead_code)]
impl SubtitlePosition {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Bottom => "Abajo",
            Self::Center => "Centro",
            Self::Top => "Arriba",
        }
    }
}

/// Estilo visual global para previsualización y quemado ASS de subtítulos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleStyle {
    pub font_size: u32,
    pub text_color: [u8; 3],
    pub outline_color: [u8; 3],
    pub outline_width: f32,
    pub position: SubtitlePosition,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_size: 42,
            text_color: [255, 255, 255],
            outline_color: [0, 0, 0],
            outline_width: 2.5,
            position: SubtitlePosition::Bottom,
        }
    }
}

/// Recurso importado en la biblioteca de medios del proyecto (video, audio o imagen).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    /// Tipo de recurso: `"video"`, `"audio"` o `"image"`.
    pub kind: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

/// Proyecto completo de edición RustMux (serializable en JSON `.ovproj` / `.rmux`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub project_fps: f64,
    #[serde(default)]
    pub media_library: Vec<MediaAsset>,
    pub video_tracks: Vec<VideoTrack>,
    pub audio_tracks: Vec<AudioTrack>,
    pub image_tracks: Vec<ImageTrack>,
    pub subtitles: Vec<SubtitleItem>,
    pub subtitles_visible: bool,
    pub subtitle_style: SubtitleStyle,
    #[serde(default)]
    pub image_effects: ImageEffects,
    pub marker_a: Option<f64>,
    pub marker_b: Option<f64>,
    pub global_mute: bool,
    pub master_volume: f32,
    next_id: u64,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".to_string(),
            canvas_width: 1280,
            canvas_height: 720,
            project_fps: 30.0,
            media_library: Vec::new(),
            video_tracks: vec![VideoTrack {
                id: 1,
                name: "V1 · Main Video".to_string(),
                muted: false,
                visible: true,
                volume: 1.0,
                clips: Vec::new(),
            }],
            audio_tracks: vec![AudioTrack {
                id: 2,
                name: "A1 · Audio / Music".to_string(),
                muted: false,
                volume: 1.0,
                clips: Vec::new(),
            }],
            image_tracks: vec![ImageTrack {
                id: 3,
                name: "IMG1 · Photos / Overlays".to_string(),
                visible: true,
                clips: Vec::new(),
            }],
            subtitles: Vec::new(),
            subtitles_visible: true,
            subtitle_style: SubtitleStyle::default(),
            image_effects: ImageEffects::default(),
            marker_a: None,
            marker_b: None,
            global_mute: false,
            master_volume: 1.0,
            next_id: 4,
        }
    }
}

impl Project {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Registra un archivo de video o audio en `media_library` evitando duplicados por ruta.
    pub fn register_media_asset(&mut self, info: &MediaInfo, kind: &str) -> MediaAsset {
        if let Some(existing) = self.media_library.iter().find(|a| a.path == info.path) {
            return existing.clone();
        }
        let id = self.alloc_id();
        let name = info
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archivo")
            .to_string();
        let asset = MediaAsset {
            id,
            path: info.path.clone(),
            name,
            kind: kind.to_string(),
            duration: info.duration.max(0.1),
            width: info.width,
            height: info.height,
            fps: if info.fps > 0.0 { info.fps } else { 30.0 },
            has_audio: info.has_audio,
        };
        self.media_library.push(asset.clone());
        asset
    }

    /// Registra una imagen en `media_library` evitando duplicados por ruta.
    pub fn register_image_asset(&mut self, path: PathBuf, dims: (u32, u32)) -> MediaAsset {
        if let Some(existing) = self.media_library.iter().find(|a| a.path == path) {
            return existing.clone();
        }
        let id = self.alloc_id();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("imagen")
            .to_string();
        let asset = MediaAsset {
            id,
            path,
            name,
            kind: "image".to_string(),
            duration: 5.0,
            width: dims.0,
            height: dims.1,
            fps: 0.0,
            has_audio: false,
        };
        self.media_library.push(asset.clone());
        asset
    }

    /// Busca la ruta física de un recurso registrado en la biblioteca por su ID.
    pub fn asset_path_by_id(&self, id: u64) -> Option<PathBuf> {
        self.media_library
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.path.clone())
    }

    /// Asegura que todos los clips cargados en las pistas tengan su recurso registrado en `media_library`.
    pub fn ensure_clips_in_library(&mut self) {
        let mut to_add_video: Vec<(PathBuf, f64, u32, u32, f64, bool)> = Vec::new();
        for t in &self.video_tracks {
            for c in &t.clips {
                to_add_video.push((
                    c.path.clone(),
                    c.source_duration,
                    c.width,
                    c.height,
                    c.fps,
                    c.has_audio,
                ));
            }
        }
        for (path, duration, width, height, fps, has_audio) in to_add_video {
            let info = MediaInfo {
                path,
                duration,
                width,
                height,
                fps,
                has_video: true,
                has_audio,
            };
            self.register_media_asset(&info, "video");
        }

        let mut to_add_audio: Vec<(PathBuf, f64)> = Vec::new();
        for t in &self.audio_tracks {
            for c in &t.clips {
                to_add_audio.push((c.path.clone(), c.source_duration));
            }
        }
        for (path, duration) in to_add_audio {
            let info = MediaInfo {
                path,
                duration,
                width: 0,
                height: 0,
                fps: 0.0,
                has_video: false,
                has_audio: true,
            };
            self.register_media_asset(&info, "audio");
        }

        let mut to_add_img: Vec<(PathBuf, (u32, u32))> = Vec::new();
        for t in &self.image_tracks {
            for ov in &t.clips {
                to_add_img.push((ov.path.clone(), (ov.source_width, ov.source_height)));
            }
        }
        for (path, dims) in to_add_img {
            self.register_image_asset(path, dims);
        }
    }

    /// Reconcilia `next_id` para evitar colisiones tras una sincronización desde la interfaz web.
    pub fn ensure_next_id(&mut self) {
        let mut max_id = self.next_id;
        for a in &self.media_library {
            max_id = max_id.max(a.id + 1);
        }
        for t in &self.video_tracks {
            max_id = max_id.max(t.id + 1);
            for c in &t.clips {
                max_id = max_id.max(c.id + 1);
            }
        }
        for t in &self.audio_tracks {
            max_id = max_id.max(t.id + 1);
            for c in &t.clips {
                max_id = max_id.max(c.id + 1);
            }
        }
        for t in &self.image_tracks {
            max_id = max_id.max(t.id + 1);
            for c in &t.clips {
                max_id = max_id.max(c.id + 1);
            }
        }
        for s in &self.subtitles {
            max_id = max_id.max(s.id + 1);
        }
        self.next_id = max_id;
    }

    /// Indica si el proyecto no tiene ningún clip de video cargado todavía.
    pub fn has_any_video_clip(&self) -> bool {
        self.video_tracks.iter().any(|t| !t.clips.is_empty())
    }

    /// Añade una nueva pista de video y devuelve su índice.
    pub fn add_video_track(&mut self) -> usize {
        let id = self.alloc_id();
        let num = self.video_tracks.len() + 1;
        self.video_tracks.push(VideoTrack {
            id,
            name: format!("Video {num}"),
            muted: false,
            visible: true,
            volume: 1.0,
            clips: Vec::new(),
        });
        self.video_tracks.len() - 1
    }

    /// Elimina una pista de video si queda al menos una pista.
    pub fn remove_video_track(&mut self, idx: usize) -> bool {
        if self.video_tracks.len() <= 1 || idx >= self.video_tracks.len() {
            return false;
        }
        self.video_tracks.remove(idx);
        true
    }

    /// Añade una nueva pista de audio y devuelve su índice.
    pub fn add_audio_track(&mut self) -> usize {
        let id = self.alloc_id();
        let num = self.audio_tracks.len() + 1;
        self.audio_tracks.push(AudioTrack {
            id,
            name: format!("Audio {num}"),
            muted: false,
            volume: 1.0,
            clips: Vec::new(),
        });
        self.audio_tracks.len() - 1
    }

    /// Elimina una pista de audio por índice.
    pub fn remove_audio_track(&mut self, idx: usize) -> bool {
        if idx >= self.audio_tracks.len() {
            return false;
        }
        self.audio_tracks.remove(idx);
        true
    }

    /// Añade una nueva pista de fotos superpuestas y devuelve su índice.
    pub fn add_image_track(&mut self) -> usize {
        let id = self.alloc_id();
        let num = self.image_tracks.len() + 1;
        self.image_tracks.push(ImageTrack {
            id,
            name: format!("Photos {num}"),
            visible: true,
            clips: Vec::new(),
        });
        self.image_tracks.len() - 1
    }

    /// Elimina una pista de fotos por índice.
    pub fn remove_image_track(&mut self, idx: usize) -> bool {
        if idx >= self.image_tracks.len() {
            return false;
        }
        self.image_tracks.remove(idx);
        true
    }

    /// Añade un clip de video a la pista indicada. Si `start` es `None`, lo concatena al final.
    pub fn add_video_clip(&mut self, track_idx: usize, media: MediaInfo, start: Option<f64>) -> u64 {
        if self.video_tracks.is_empty() {
            self.add_video_track();
        }
        let target_idx = track_idx.min(self.video_tracks.len() - 1);

        // Si es el primer clip del proyecto, adoptar su resolución y FPS como base del lienzo.
        if !self.has_any_video_clip() && media.width > 0 && media.height > 0 {
            self.canvas_width = make_even(media.width);
            self.canvas_height = make_even(media.height);
            if media.fps > 1.0 {
                self.project_fps = media.fps;
            }
        }

        let timeline_start = start.unwrap_or_else(|| {
            self.video_tracks[target_idx]
                .clips
                .iter()
                .map(|c| c.timeline_end())
                .fold(0.0, f64::max)
        });

        let label = media
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video")
            .to_string();
        let dur = media.duration.max(0.1);
        let id = self.alloc_id();

        self.video_tracks[target_idx].clips.push(VideoClip {
            id,
            path: media.path,
            label,
            timeline_start: timeline_start.max(0.0),
            trim_in: 0.0,
            trim_out: dur,
            source_duration: dur,
            width: media.width,
            height: media.height,
            fps: if media.fps > 0.0 { media.fps } else { 30.0 },
            has_audio: media.has_audio,
            muted: false,
            volume: 1.0,
            pos_x: 0.0,
            pos_y: 0.0,
            scale: 1.0,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            flip_h: false,
            flip_v: false,
            rotation: 0,
            chroma_key: ChromaKeyConfig::default(),
        });
        id
    }

    /// Añade un clip de audio a la pista indicada.
    pub fn add_audio_clip(&mut self, track_idx: usize, media: MediaInfo, start: Option<f64>) -> u64 {
        if self.audio_tracks.is_empty() {
            self.add_audio_track();
        }
        let target_idx = track_idx.min(self.audio_tracks.len() - 1);
        let timeline_start = start.unwrap_or_else(|| {
            self.audio_tracks[target_idx]
                .clips
                .iter()
                .map(|c| c.timeline_end())
                .fold(0.0, f64::max)
        });

        let label = media
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio")
            .to_string();
        let dur = media.duration.max(0.1);
        let id = self.alloc_id();

        self.audio_tracks[target_idx].clips.push(AudioClip {
            id,
            path: media.path,
            label,
            timeline_start: timeline_start.max(0.0),
            trim_in: 0.0,
            trim_out: dur,
            source_duration: dur,
            muted: false,
            volume: 1.0,
        });
        id
    }

    /// Añade una foto superpuesta en la pista de imágenes indicada.
    pub fn add_image_overlay(
        &mut self,
        track_idx: usize,
        path: PathBuf,
        dims: (u32, u32),
        start: f64,
        duration: f64,
    ) -> u64 {
        if self.image_tracks.is_empty() {
            self.add_image_track();
        }
        let target_idx = track_idx.min(self.image_tracks.len() - 1);
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("imagen")
            .to_string();
        let id = self.alloc_id();
        let scale = 0.30_f32;
        let overlay = ImageOverlay {
            id,
            path,
            label,
            timeline_start: start.max(0.0),
            duration: duration.max(0.2),
            pos_x: 0.05,
            pos_y: 0.05,
            scale,
            opacity: 1.0,
            source_width: dims.0,
            source_height: dims.1,
            blend_mode: BlendMode::Normal,
            flip_h: false,
            flip_v: false,
            rotation: 0,
            chroma_key: ChromaKeyConfig::default(),
        };
        self.image_tracks[target_idx].clips.push(overlay);
        id
    }

    /// Añade un nuevo subtítulo y mantiene la lista ordenada por tiempo de inicio.
    pub fn add_subtitle(&mut self, start: f64, end: f64, text: String) -> u64 {
        let id = self.alloc_id();
        let s = start.max(0.0);
        let e = end.max(s + 0.1);
        self.subtitles.push(SubtitleItem {
            id,
            start: s,
            end: e,
            text,
        });
        self.subtitles
            .sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        id
    }

    /// Devuelve el rango ordenado `(inicio, fin)` de los marcadores A y B si ambos existen.
    pub fn ab_range(&self) -> Option<(f64, f64)> {
        match (self.marker_a, self.marker_b) {
            (Some(a), Some(b)) if (b - a).abs() >= 0.05 => {
                if a <= b {
                    Some((a.max(0.0), b.max(0.0)))
                } else {
                    Some((b.max(0.0), a.max(0.0)))
                }
            }
            _ => None,
        }
    }

    /// Duración total del proyecto tomando el final del elemento más lejano.
    pub fn total_duration(&self) -> f64 {
        let v_max = self
            .video_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(VideoClip::timeline_end)
            .fold(0.0, f64::max);
        let a_max = self
            .audio_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(AudioClip::timeline_end)
            .fold(0.0, f64::max);
        let i_max = self
            .image_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(ImageOverlay::timeline_end)
            .fold(0.0, f64::max);
        let s_max = self
            .subtitles
            .iter()
            .map(|s| s.end)
            .fold(0.0, f64::max);
        v_max.max(a_max).max(i_max).max(s_max)
    }

    /// Divide en dos el elemento seleccionado en el instante `time`.
    pub fn split_clip_at(&mut self, selection: Selection, time: f64) -> Result<Selection, String> {
        const MIN_SEG: f64 = 0.05;
        match selection {
            Selection::VideoClip { track_idx, clip_id } => {
                let track = self
                    .video_tracks
                    .get(track_idx)
                    .ok_or_else(|| "La pista de video seleccionada no existe.".to_string())?;
                let pos = track
                    .clips
                    .iter()
                    .position(|c| c.id == clip_id)
                    .ok_or_else(|| "El clip de video seleccionado no existe.".to_string())?;
                let clip = &track.clips[pos];
                if time <= clip.timeline_start + MIN_SEG || time >= clip.timeline_end() - MIN_SEG {
                    return Err("Mueve el cabezal al interior del clip para poder dividirlo.".into());
                }
                let offset = time - clip.timeline_start;
                let mut right = clip.clone();
                right.timeline_start = time;
                right.trim_in = right.trim_in + offset;
                let new_id = self.alloc_id();
                right.id = new_id;

                let left = &mut self.video_tracks[track_idx].clips[pos];
                left.trim_out = left.trim_in + offset;
                self.video_tracks[track_idx].clips.insert(pos + 1, right);
                Ok(Selection::VideoClip {
                    track_idx,
                    clip_id: new_id,
                })
            }
            Selection::AudioClip { track_idx, clip_id } => {
                let track = self
                    .audio_tracks
                    .get(track_idx)
                    .ok_or_else(|| "La pista de audio seleccionada no existe.".to_string())?;
                let pos = track
                    .clips
                    .iter()
                    .position(|c| c.id == clip_id)
                    .ok_or_else(|| "El clip de audio seleccionado no existe.".to_string())?;
                let clip = &track.clips[pos];
                if time <= clip.timeline_start + MIN_SEG || time >= clip.timeline_end() - MIN_SEG {
                    return Err("Mueve el cabezal al interior del audio para poder dividirlo.".into());
                }
                let offset = time - clip.timeline_start;
                let mut right = clip.clone();
                right.timeline_start = time;
                right.trim_in = right.trim_in + offset;
                let new_id = self.alloc_id();
                right.id = new_id;

                let left = &mut self.audio_tracks[track_idx].clips[pos];
                left.trim_out = left.trim_in + offset;
                self.audio_tracks[track_idx].clips.insert(pos + 1, right);
                Ok(Selection::AudioClip {
                    track_idx,
                    clip_id: new_id,
                })
            }
            Selection::ImageOverlay { track_idx, clip_id } => {
                let track = self
                    .image_tracks
                    .get(track_idx)
                    .ok_or_else(|| "La pista de fotos seleccionada no existe.".to_string())?;
                let pos = track
                    .clips
                    .iter()
                    .position(|c| c.id == clip_id)
                    .ok_or_else(|| "La foto seleccionada no existe.".to_string())?;
                let clip = &track.clips[pos];
                if time <= clip.timeline_start + MIN_SEG || time >= clip.timeline_end() - MIN_SEG {
                    return Err("Mueve el cabezal al interior de la foto para poder dividirla.".into());
                }
                let offset = time - clip.timeline_start;
                let mut right = clip.clone();
                right.timeline_start = time;
                right.duration = right.duration - offset;
                let new_id = self.alloc_id();
                right.id = new_id;

                let left = &mut self.image_tracks[track_idx].clips[pos];
                left.duration = offset;
                self.image_tracks[track_idx].clips.insert(pos + 1, right);
                Ok(Selection::ImageOverlay {
                    track_idx,
                    clip_id: new_id,
                })
            }
            Selection::Subtitle { sub_id } => {
                let pos = self
                    .subtitles
                    .iter()
                    .position(|s| s.id == sub_id)
                    .ok_or_else(|| "El subtítulo seleccionado no existe.".to_string())?;
                let sub = &self.subtitles[pos];
                if time <= sub.start + MIN_SEG || time >= sub.end - MIN_SEG {
                    return Err("Mueve el cabezal al interior del subtítulo para dividirlo.".into());
                }
                let mut right = sub.clone();
                let new_id = self.alloc_id();
                right.id = new_id;
                right.start = time;
                self.subtitles[pos].end = time;
                self.subtitles.insert(pos + 1, right);
                Ok(Selection::Subtitle { sub_id: new_id })
            }
            Selection::None => Err("Selecciona primero un clip en la línea de tiempo.".into()),
        }
    }

    /// Elimina el elemento actualmente seleccionado.
    #[allow(dead_code)]
    pub fn delete_selection(&mut self, selection: Selection) -> bool {
        match selection {
            Selection::VideoClip { track_idx, clip_id } => {
                if let Some(track) = self.video_tracks.get_mut(track_idx) {
                    let before = track.clips.len();
                    track.clips.retain(|c| c.id != clip_id);
                    return track.clips.len() < before;
                }
            }
            Selection::AudioClip { track_idx, clip_id } => {
                if let Some(track) = self.audio_tracks.get_mut(track_idx) {
                    let before = track.clips.len();
                    track.clips.retain(|c| c.id != clip_id);
                    return track.clips.len() < before;
                }
            }
            Selection::ImageOverlay { track_idx, clip_id } => {
                if let Some(track) = self.image_tracks.get_mut(track_idx) {
                    let before = track.clips.len();
                    track.clips.retain(|c| c.id != clip_id);
                    return track.clips.len() < before;
                }
            }
            Selection::Subtitle { sub_id } => {
                let before = self.subtitles.len();
                self.subtitles.retain(|s| s.id != sub_id);
                return self.subtitles.len() < before;
            }
            Selection::None => {}
        }
        false
    }

    /// Recorta todo el proyecto para conservar únicamente el intervalo `[A, B]` y lo mueve a `0.0`.
    pub fn keep_only_range_ab(&mut self) -> Result<(), String> {
        let (a, b) = self
            .ab_range()
            .ok_or_else(|| "Define primero los marcadores A y B con una separación válida.".to_string())?;
        const MIN_SEG: f64 = 0.02;

        for track in &mut self.video_tracks {
            let mut kept = Vec::new();
            for mut clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                let inter_start = c_start.max(a);
                let inter_end = c_end.min(b);
                if inter_end - inter_start >= MIN_SEG {
                    let trim_shift = inter_start - c_start;
                    clip.trim_in += trim_shift;
                    clip.trim_out = clip.trim_in + (inter_end - inter_start);
                    clip.timeline_start = inter_start - a;
                    kept.push(clip);
                }
            }
            track.clips = kept;
        }

        for track in &mut self.audio_tracks {
            let mut kept = Vec::new();
            for mut clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                let inter_start = c_start.max(a);
                let inter_end = c_end.min(b);
                if inter_end - inter_start >= MIN_SEG {
                    let trim_shift = inter_start - c_start;
                    clip.trim_in += trim_shift;
                    clip.trim_out = clip.trim_in + (inter_end - inter_start);
                    clip.timeline_start = inter_start - a;
                    kept.push(clip);
                }
            }
            track.clips = kept;
        }

        for track in &mut self.image_tracks {
            let mut kept = Vec::new();
            for mut clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                let inter_start = c_start.max(a);
                let inter_end = c_end.min(b);
                if inter_end - inter_start >= MIN_SEG {
                    clip.timeline_start = inter_start - a;
                    clip.duration = inter_end - inter_start;
                    kept.push(clip);
                }
            }
            track.clips = kept;
        }

        let mut kept_subs = Vec::new();
        for mut sub in self.subtitles.drain(..) {
            let inter_start = sub.start.max(a);
            let inter_end = sub.end.min(b);
            if inter_end - inter_start >= MIN_SEG {
                sub.start = inter_start - a;
                sub.end = inter_end - a;
                kept_subs.push(sub);
            }
        }
        self.subtitles = kept_subs;
        self.marker_a = None;
        self.marker_b = None;
        Ok(())
    }

    /// Elimina el segmento `[A, B]` de todas las pistas. Si `ripple` es true, cierra el hueco.
    pub fn delete_range_ab(&mut self, ripple: bool) -> Result<(), String> {
        let (a, b) = self
            .ab_range()
            .ok_or_else(|| "Define primero los marcadores A y B con una separación válida.".to_string())?;
        let removed_len = b - a;
        const MIN_SEG: f64 = 0.02;

        // Videos
        let mut next_id = self.next_id;
        for track in &mut self.video_tracks {
            let mut updated = Vec::new();
            for clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                if c_end <= a {
                    updated.push(clip);
                } else if c_start >= b {
                    let mut c = clip;
                    if ripple {
                        c.timeline_start = (c.timeline_start - removed_len).max(0.0);
                    }
                    updated.push(c);
                } else {
                    // Parte izquierda antes de A
                    if a - c_start >= MIN_SEG {
                        let mut left = clip.clone();
                        left.trim_out = left.trim_in + (a - c_start);
                        updated.push(left);
                    }
                    // Parte derecha después de B
                    if c_end - b >= MIN_SEG {
                        let mut right = clip.clone();
                        right.id = next_id;
                        next_id += 1;
                        let shift = b - c_start;
                        right.trim_in += shift;
                        right.timeline_start = if ripple { a } else { b };
                        updated.push(right);
                    }
                }
            }
            track.clips = updated;
        }

        // Audios
        for track in &mut self.audio_tracks {
            let mut updated = Vec::new();
            for clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                if c_end <= a {
                    updated.push(clip);
                } else if c_start >= b {
                    let mut c = clip;
                    if ripple {
                        c.timeline_start = (c.timeline_start - removed_len).max(0.0);
                    }
                    updated.push(c);
                } else {
                    if a - c_start >= MIN_SEG {
                        let mut left = clip.clone();
                        left.trim_out = left.trim_in + (a - c_start);
                        updated.push(left);
                    }
                    if c_end - b >= MIN_SEG {
                        let mut right = clip.clone();
                        right.id = next_id;
                        next_id += 1;
                        let shift = b - c_start;
                        right.trim_in += shift;
                        right.timeline_start = if ripple { a } else { b };
                        updated.push(right);
                    }
                }
            }
            track.clips = updated;
        }

        // Fotos superpuestas
        for track in &mut self.image_tracks {
            let mut updated = Vec::new();
            for clip in track.clips.drain(..) {
                let c_start = clip.timeline_start;
                let c_end = clip.timeline_end();
                if c_end <= a {
                    updated.push(clip);
                } else if c_start >= b {
                    let mut c = clip;
                    if ripple {
                        c.timeline_start = (c.timeline_start - removed_len).max(0.0);
                    }
                    updated.push(c);
                } else {
                    if a - c_start >= MIN_SEG {
                        let mut left = clip.clone();
                        left.duration = a - c_start;
                        updated.push(left);
                    }
                    if c_end - b >= MIN_SEG {
                        let mut right = clip.clone();
                        right.id = next_id;
                        next_id += 1;
                        right.duration = c_end - b;
                        right.timeline_start = if ripple { a } else { b };
                        updated.push(right);
                    }
                }
            }
            track.clips = updated;
        }

        // Subtítulos
        let mut updated_subs = Vec::new();
        for sub in self.subtitles.drain(..) {
            if sub.end <= a {
                updated_subs.push(sub);
            } else if sub.start >= b {
                let mut s = sub;
                if ripple {
                    s.start = (s.start - removed_len).max(0.0);
                    s.end = (s.end - removed_len).max(0.0);
                }
                updated_subs.push(s);
            } else {
                if a - sub.start >= MIN_SEG {
                    let mut left = sub.clone();
                    left.end = a;
                    updated_subs.push(left);
                }
                if sub.end - b >= MIN_SEG {
                    let mut right = sub.clone();
                    right.id = next_id;
                    next_id += 1;
                    right.start = if ripple { a } else { b };
                    right.end = if ripple {
                        sub.end - removed_len
                    } else {
                        sub.end
                    };
                    updated_subs.push(right);
                }
            }
        }
        self.subtitles = updated_subs;
        self.next_id = next_id;
        self.marker_a = None;
        self.marker_b = None;
        Ok(())
    }

    /// Devuelve el clip de video superior visible activo en el instante `t`.
    #[allow(dead_code)]
    pub fn active_video_clip_at(&self, t: f64) -> Option<(usize, &VideoClip)> {
        // Las pistas con mayor índice se consideran capas superiores.
        for (idx, track) in self.video_tracks.iter().enumerate().rev() {
            if !track.visible {
                continue;
            }
            if let Some(clip) = track
                .clips
                .iter()
                .rev()
                .find(|c| t >= c.timeline_start && t < c.timeline_end())
            {
                return Some((idx, clip));
            }
        }
        None
    }

    /// Guarda el proyecto en un archivo JSON `.ovproj`.
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Error al serializar el proyecto: {e}"))?;
        std::fs::write(path, json)
            .map_err(|e| format!("No se pudo guardar el proyecto en {}: {e}", path.display()))
    }

    /// Carga un proyecto desde un archivo JSON `.ovproj`.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("No se pudo leer el proyecto {}: {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Formato de proyecto inválido en {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media_dummy(nombre: &str, dur: f64) -> MediaInfo {
        MediaInfo {
            path: PathBuf::from(nombre),
            duration: dur,
            width: 1280,
            height: 720,
            fps: 30.0,
            has_video: true,
            has_audio: true,
        }
    }

    #[test]
    fn gestiona_pistas_clips_y_division() {
        let mut p = Project::default();
        let v_idx2 = p.add_video_track();
        let a_idx2 = p.add_audio_track();
        let i_idx2 = p.add_image_track();
        assert_eq!(v_idx2, 1);
        assert_eq!(a_idx2, 1);
        assert_eq!(i_idx2, 1);

        let cid = p.add_video_clip(0, media_dummy("clip.mp4", 10.0), Some(0.0));
        assert!((p.total_duration() - 10.0).abs() < 0.01);

        let right_sel = p
            .split_clip_at(Selection::VideoClip { track_idx: 0, clip_id: cid }, 4.0)
            .unwrap();
        assert_eq!(p.video_tracks[0].clips.len(), 2);
        assert!((p.video_tracks[0].clips[0].duration() - 4.0).abs() < 0.01);
        assert!((p.video_tracks[0].clips[1].duration() - 6.0).abs() < 0.01);
        assert!(matches!(right_sel, Selection::VideoClip { track_idx: 0, .. }));
    }

    #[test]
    fn conserva_y_elimina_rango_ab() {
        let mut p = Project::default();
        p.add_video_clip(0, media_dummy("clip.mp4", 10.0), Some(0.0));
        p.add_subtitle(1.0, 5.0, "Hola".to_string());
        p.marker_a = Some(2.0);
        p.marker_b = Some(6.0);
        p.keep_only_range_ab().unwrap();
        assert!((p.total_duration() - 4.0).abs() < 0.01);
        assert_eq!(p.subtitles.len(), 1);
        assert!((p.subtitles[0].start - 0.0).abs() < 0.01);
        assert!((p.subtitles[0].end - 3.0).abs() < 0.01);

        p.marker_a = Some(1.0);
        p.marker_b = Some(2.0);
        p.delete_range_ab(true).unwrap();
        assert!((p.total_duration() - 3.0).abs() < 0.01);
        assert_eq!(p.video_tracks[0].clips.len(), 2);
    }

    #[test]
    fn serializa_y_deserializa_proyecto() {
        let mut p = Project::default();
        p.add_video_clip(0, media_dummy("a.mp4", 5.0), None);
        p.audio_tracks[0].muted = true;
        p.add_image_overlay(0, PathBuf::from("logo.png"), (200, 100), 1.0, 3.0);
        let tmp = std::env::temp_dir().join("rustmux_test_proj.rmux");
        p.save_to_file(&tmp).unwrap();
        let loaded = Project::load_from_file(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.video_tracks[0].clips.len(), 1);
        assert!(loaded.audio_tracks[0].muted);
        assert_eq!(loaded.image_tracks[0].clips.len(), 1);
    }

    #[test]
    fn efectos_y_composicion_retrocompatibles() {
        // Proyecto legado sin image_effects ni campos de composición en VideoClip/ImageOverlay.
        let legacy_json = r#"{
            "name": "Legado",
            "canvas_width": 1280,
            "canvas_height": 720,
            "project_fps": 30.0,
            "media_library": [],
            "video_tracks": [{
                "id": 1,
                "name": "V1",
                "muted": false,
                "visible": true,
                "volume": 1.0,
                "clips": [{
                    "id": 10,
                    "path": "clip.mp4",
                    "label": "clip.mp4",
                    "timeline_start": 0.0,
                    "trim_in": 0.0,
                    "trim_out": 5.0,
                    "source_duration": 5.0,
                    "width": 1280,
                    "height": 720,
                    "fps": 30.0,
                    "has_audio": true,
                    "muted": false,
                    "volume": 1.0,
                    "pos_x": 0.0,
                    "pos_y": 0.0,
                    "scale": 1.0,
                    "opacity": 1.0
                }]
            }],
            "audio_tracks": [],
            "image_tracks": [{
                "id": 2,
                "name": "IMG1",
                "visible": true,
                "clips": [{
                    "id": 20,
                    "path": "foto.png",
                    "label": "foto.png",
                    "timeline_start": 0.0,
                    "duration": 2.0,
                    "pos_x": 0.1,
                    "pos_y": 0.1,
                    "scale": 0.3,
                    "opacity": 1.0
                }]
            }],
            "subtitles": [],
            "subtitles_visible": true,
            "subtitle_style": {
                "font_size": 42,
                "text_color": [255, 255, 255],
                "outline_color": [0, 0, 0],
                "outline_width": 2.5,
                "position": "Bottom"
            },
            "marker_a": null,
            "marker_b": null,
            "global_mute": false,
            "master_volume": 1.0,
            "next_id": 25
        }"#;

        let proj: Project = serde_json::from_str(legacy_json).expect("Debe deserializar JSON antiguo");
        assert!(!proj.image_effects.enabled);
        assert!(!proj.image_effects.is_active());
        assert_eq!(proj.video_tracks[0].clips[0].blend_mode, BlendMode::Normal);
        assert!(!proj.video_tracks[0].clips[0].has_custom_composition());
        assert_eq!(proj.image_tracks[0].clips[0].blend_mode, BlendMode::Normal);

        // Validar is_active() con distintas configuraciones.
        let mut fx = ImageEffects::default();
        assert!(!fx.is_active());
        fx.brightness = 0.2;
        assert!(!fx.is_active(), "No debe estar activo si enabled=false");
        fx.enabled = true;
        assert!(fx.is_active());

        let mut fx_neutral = ImageEffects::default();
        fx_neutral.enabled = true;
        assert!(!fx_neutral.is_active(), "Valores neutros no cuentan como activos");

        // Validar ffmpeg_hex() de ChromaKeyConfig.
        let mut ck = ChromaKeyConfig::default();
        assert_eq!(ck.ffmpeg_hex(), "0x00ff00");
        ck.color = "#1A2b3C".to_string();
        assert_eq!(ck.ffmpeg_hex(), "0x1a2b3c");
        ck.color = "invalido".to_string();
        assert_eq!(ck.ffmpeg_hex(), "0x00ff00");

        // Validar has_custom_composition() en VideoClip.
        let mut clip = proj.video_tracks[0].clips[0].clone();
        assert!(!clip.has_custom_composition());
        clip.blend_mode = BlendMode::Screen;
        assert!(clip.has_custom_composition());
        clip.blend_mode = BlendMode::Normal;
        clip.chroma_key.enabled = true;
        assert!(clip.has_custom_composition());
        clip.chroma_key.enabled = false;
        clip.rotation = 90;
        assert!(clip.has_custom_composition());
    }
}
