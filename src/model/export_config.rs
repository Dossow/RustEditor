//! Opciones de exportación (FPS, calidad, códec, rango A-B) y configuración opcional de Blur v1.9.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Rango temporal a exportar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportRangeMode {
    FullProject,
    RangeAB,
}

/// Códec de video de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    H264Cpu,
    H264Nvenc,
    H265Cpu,
    H265Nvenc,
    Vp9,
}

#[allow(dead_code)]
impl VideoCodec {
    #[allow(dead_code)]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::H264Cpu => "H.264 (CPU / libx264)",
            Self::H264Nvenc => "H.264 (GPU NVIDIA / NVENC)",
            Self::H265Cpu => "H.265 / HEVC (CPU / libx265)",
            Self::H265Nvenc => "H.265 / HEVC (GPU NVIDIA / NVENC)",
            Self::Vp9 => "VP9 (WebM)",
        }
    }

    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::H264Cpu => "libx264",
            Self::H264Nvenc => "h264_nvenc",
            Self::H265Cpu => "libx265",
            Self::H265Nvenc => "hevc_nvenc",
            Self::Vp9 => "libvpx-vp9",
        }
    }
}

/// Preajuste rápido de calidad de exportación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    Lossless,
    Ultra,
    High,
    Medium,
    Low,
    Custom,
}

#[allow(dead_code)]
impl QualityPreset {
    #[allow(dead_code)]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Lossless => "Sin pérdida (CRF 0)",
            Self::Ultra => "Ultra (CRF 14)",
            Self::High => "Alta (CRF 18)",
            Self::Medium => "Media (CRF 23)",
            Self::Low => "Baja (CRF 28)",
            Self::Custom => "Personalizado",
        }
    }

    pub fn crf_value(self) -> Option<u32> {
        match self {
            Self::Lossless => Some(0),
            Self::Ultra => Some(14),
            Self::High => Some(18),
            Self::Medium => Some(23),
            Self::Low => Some(28),
            Self::Custom => None,
        }
    }
}

/// Modo de control de calidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityMode {
    Crf,
    BitrateKbps,
}

/// Cómo incluir los subtítulos en el archivo exportado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubtitleExportMode {
    BurnIn,
    SoftTrack,
}

#[allow(dead_code)]
impl SubtitleExportMode {
    #[allow(dead_code)]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::BurnIn => "Quemados en la imagen (ASS)",
            Self::SoftTrack => "Pista de subtítulos (SRT)",
        }
    }
}

/// Resolución de salida opcional para escalar la exportación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionOverride {
    Original,
    P480,
    P720,
    P1080,
    P1440,
    P2160,
    Scale2x,
    Vertical1080,
    Custom(u32, u32),
}

impl ResolutionOverride {
    #[allow(dead_code)]
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Original => "Original del proyecto",
            Self::P480 => "854x480 (SD)",
            Self::P720 => "1280x720 (HD)",
            Self::P1080 => "1920x1080 (Full HD)",
            Self::P1440 => "2560x1440 (2K QHD)",
            Self::P2160 => "3840x2160 (4K UHD)",
            Self::Scale2x => "2x Resolución original",
            Self::Vertical1080 => "1080x1920 (Vertical 9:16)",
            Self::Custom(_, _) => "Personalizada",
        }
    }

    pub fn resolve(self, base_w: u32, base_h: u32) -> (u32, u32) {
        match self {
            Self::Original => (base_w, base_h),
            Self::P480 => (854, 480),
            Self::P720 => (1280, 720),
            Self::P1080 => (1920, 1080),
            Self::P1440 => (2560, 1440),
            Self::P2160 => (3840, 2160),
            Self::Scale2x => (
                base_w.saturating_mul(2).clamp(16, 7680),
                base_h.saturating_mul(2).clamp(16, 4320),
            ),
            Self::Vertical1080 => (1080, 1920),
            Self::Custom(w, h) => (w.clamp(16, 7680), h.clamp(16, 4320)),
        }
    }
}

/// Algoritmo de interpolación de píxeles usado por FFmpeg al escalar el video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScaleAlgorithm {
    #[default]
    Lanczos,
    Spline,
    Bicubic,
    Bilinear,
}

impl ScaleAlgorithm {
    /// Banderas `flags=` para el filtro `scale` de FFmpeg.
    pub fn ffmpeg_flags(self) -> &'static str {
        match self {
            Self::Lanczos => "lanczos+accurate_rnd+full_chroma_int",
            Self::Spline => "spline+accurate_rnd+full_chroma_int",
            Self::Bicubic => "bicubic",
            Self::Bilinear => "bilinear",
        }
    }
}

/// Opciones opcionales de mejora visual de video aplicadas al exportar.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoEnhanceOptions {
    pub enabled: bool,
    /// Intensidad de nitidez adaptativa (`cas`), en rango `0.0..=1.0`.
    pub sharpen_strength: f32,
    /// Reducción de ruido temporal/espacial (`hqdn3d`) antes de escalar.
    pub denoise: bool,
    /// Eliminación de bandas de color (`deband`).
    pub deband: bool,
    /// Ajuste de contraste (`eq`), `1.0` = sin cambio.
    pub contrast: f32,
    /// Ajuste de saturación (`eq`), `1.0` = sin cambio.
    pub saturation: f32,
}

impl Default for VideoEnhanceOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            sharpen_strength: 0.35,
            denoise: false,
            deband: false,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Configuración de exportación de video/recorte.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportOptions {
    pub output_path: PathBuf,
    pub range_mode: ExportRangeMode,
    pub container: String,
    /// Copia directa sin recodificar (estilo Avidemux, opcional y solo cuando es compatible).
    pub stream_copy: bool,
    /// Activa el cambio manual de FPS de salida (opcional).
    pub custom_fps_enabled: bool,
    pub custom_fps: f64,
    pub codec: VideoCodec,
    pub quality_preset: QualityPreset,
    pub quality_mode: QualityMode,
    pub crf: u32,
    pub bitrate_kbps: u32,
    pub resolution: ResolutionOverride,
    #[serde(default)]
    pub scale_algorithm: ScaleAlgorithm,
    #[serde(default)]
    pub enhance: VideoEnhanceOptions,
    pub include_audio: bool,
    pub include_overlays: bool,
    #[serde(default = "default_true")]
    pub include_effects: bool,
    pub include_subtitles: bool,
    pub subtitle_mode: SubtitleExportMode,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            output_path: PathBuf::new(),
            range_mode: ExportRangeMode::FullProject,
            container: "mp4".to_string(),
            stream_copy: false,
            custom_fps_enabled: false,
            custom_fps: 60.0,
            codec: VideoCodec::H264Cpu,
            quality_preset: QualityPreset::High,
            quality_mode: QualityMode::Crf,
            crf: 18,
            bitrate_kbps: 8000,
            resolution: ResolutionOverride::Original,
            scale_algorithm: ScaleAlgorithm::Lanczos,
            enhance: VideoEnhanceOptions::default(),
            include_audio: true,
            include_overlays: true,
            include_effects: true,
            include_subtitles: true,
            subtitle_mode: SubtitleExportMode::BurnIn,
        }
    }
}

/// Configuración opcional para procesar la salida con `blur.exe` (formato `[blur v1.9]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlurConfig {
    /// Habilita o deshabilita completamente el paso opcional por `blur.exe`.
    pub enabled: bool,
    pub blur: bool,
    pub blur_amount: f32,
    pub blur_output_fps: u32,
    pub sync_fps_with_export: bool,
    pub blur_weighting: String,
    pub interpolate: bool,
    pub interpolated_fps: u32,
    pub quality: u32,
    pub sync_quality_with_export: bool,
    pub deduplicate: bool,
    pub input_timescale: f32,
    pub output_timescale: f32,
    pub adjust_timescaled_audio_pitch: bool,
    pub brightness: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub gpu_interpolation: bool,
    pub gpu_rendering: bool,
    pub gpu_type: String,
    pub blur_weighting_gaussian_std_dev: f32,
    pub blur_weighting_triangle_reverse: bool,
    pub blur_weighting_bound: String,
    pub interpolation_preset: String,
    pub interpolation_algorithm: u32,
    pub interpolation_mask_area: u32,
    pub custom_ffmpeg_filters: String,
    pub use_custom_cfg_file: bool,
    pub custom_cfg_path: Option<PathBuf>,
}

impl Default for BlurConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            blur: true,
            blur_amount: 1.0,
            blur_output_fps: 60,
            sync_fps_with_export: true,
            blur_weighting: "equal".to_string(),
            interpolate: true,
            interpolated_fps: 300,
            quality: 20,
            sync_quality_with_export: true,
            deduplicate: true,
            input_timescale: 1.0,
            output_timescale: 1.0,
            adjust_timescaled_audio_pitch: false,
            brightness: 1.0,
            saturation: 1.0,
            contrast: 1.0,
            gpu_interpolation: true,
            gpu_rendering: false,
            gpu_type: "nvidia".to_string(),
            blur_weighting_gaussian_std_dev: 2.0,
            blur_weighting_triangle_reverse: false,
            blur_weighting_bound: "[0,1]".to_string(),
            interpolation_preset: "weak".to_string(),
            interpolation_algorithm: 23,
            interpolation_mask_area: 0,
            custom_ffmpeg_filters: String::new(),
            use_custom_cfg_file: false,
            custom_cfg_path: None,
        }
    }
}

impl BlurConfig {
    /// Serializa la configuración en el formato exacto `[blur v1.9]` esperado por `blur.exe`.
    pub fn to_cfg_v19(
        &self,
        container: &str,
        export_fps: Option<f64>,
        export_crf: Option<u32>,
    ) -> String {
        let out_fps = if self.sync_fps_with_export {
            export_fps
                .map(|f| f.round().clamp(1.0, 1000.0) as u32)
                .unwrap_or(self.blur_output_fps)
        } else {
            self.blur_output_fps
        };

        let quality = if self.sync_quality_with_export {
            export_crf.unwrap_or(self.quality).clamp(0, 51)
        } else {
            self.quality.clamp(0, 51)
        };

        let clean_container = container.trim().trim_start_matches('.').to_lowercase();
        let final_container = if clean_container.is_empty() {
            "mp4"
        } else {
            &clean_container
        };

        format!(
            "[blur v1.9]\n\
- blur\n\
blur: {}\n\
blur amount: {}\n\
blur output fps: {}\n\
blur weighting: {}\n\
\n\
- interpolation\n\
interpolate: {}\n\
interpolated fps: {}\n\
\n\
- rendering\n\
quality: {}\n\
deduplicate: {}\n\
preview: false\n\
detailed filenames: false\n\
\n\
- timescale\n\
input timescale: {}\n\
output timescale: {}\n\
adjust timescaled audio pitch: {}\n\
\n\
- filters\n\
brightness: {}\n\
saturation: {}\n\
contrast: {}\n\
\n\
- advanced rendering\n\
gpu interpolation: {}\n\
gpu rendering: {}\n\
gpu type (nvidia/amd/intel): {}\n\
video container: {}\n\
custom ffmpeg filters: {}\n\
\n\
- advanced blur\n\
blur weighting gaussian std dev: {}\n\
blur weighting triangle reverse: {}\n\
blur weighting bound: {}\n\
\n\
- advanced interpolation\n\
interpolation preset: {}\n\
interpolation algorithm: {}\n\
interpolation mask area: {}\n",
            self.blur,
            self.blur_amount,
            out_fps.max(1),
            self.blur_weighting.trim(),
            self.interpolate,
            self.interpolated_fps.max(1),
            quality,
            self.deduplicate,
            self.input_timescale,
            self.output_timescale,
            self.adjust_timescaled_audio_pitch,
            self.brightness,
            self.saturation,
            self.contrast,
            self.gpu_interpolation,
            self.gpu_rendering,
            self.gpu_type.trim(),
            final_container,
            self.custom_ffmpeg_filters.trim(),
            self.blur_weighting_gaussian_std_dev,
            self.blur_weighting_triangle_reverse,
            self.blur_weighting_bound.trim(),
            self.interpolation_preset.trim(),
            self.interpolation_algorithm,
            self.interpolation_mask_area,
        )
    }

    /// Carga valores desde un archivo `.blur-config.cfg` existente conservando `enabled`.
    pub fn from_cfg_str(content: &str, keep_enabled: bool) -> Self {
        let mut cfg = Self::default();
        cfg.enabled = keep_enabled;
        cfg.sync_fps_with_export = false;
        cfg.sync_quality_with_export = false;

        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('[') || line.starts_with('-') {
                continue;
            }
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let key = k.trim().to_lowercase();
            let val = v.trim();
            match key.as_str() {
                "blur" => cfg.blur = parse_bool(val, cfg.blur),
                "blur amount" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.blur_amount = x;
                    }
                }
                "blur output fps" => {
                    if let Ok(x) = val.parse::<u32>() {
                        cfg.blur_output_fps = x.max(1);
                    }
                }
                "blur weighting" => cfg.blur_weighting = val.to_string(),
                "interpolate" => cfg.interpolate = parse_bool(val, cfg.interpolate),
                "interpolated fps" => {
                    if let Ok(x) = val.parse::<u32>() {
                        cfg.interpolated_fps = x.max(1);
                    }
                }
                "quality" => {
                    if let Ok(x) = val.parse::<u32>() {
                        cfg.quality = x.min(51);
                    }
                }
                "deduplicate" => cfg.deduplicate = parse_bool(val, cfg.deduplicate),
                "input timescale" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.input_timescale = x.max(0.05);
                    }
                }
                "output timescale" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.output_timescale = x.max(0.05);
                    }
                }
                "adjust timescaled audio pitch" => {
                    cfg.adjust_timescaled_audio_pitch =
                        parse_bool(val, cfg.adjust_timescaled_audio_pitch);
                }
                "brightness" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.brightness = x;
                    }
                }
                "saturation" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.saturation = x;
                    }
                }
                "contrast" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.contrast = x;
                    }
                }
                "gpu interpolation" => {
                    cfg.gpu_interpolation = parse_bool(val, cfg.gpu_interpolation);
                }
                "gpu rendering" => {
                    cfg.gpu_rendering = parse_bool(val, cfg.gpu_rendering);
                }
                "gpu" => {
                    cfg.gpu_interpolation = parse_bool(val, cfg.gpu_interpolation);
                }
                "gpu type (nvidia/amd/intel)" => cfg.gpu_type = val.to_string(),
                "custom ffmpeg filters" => cfg.custom_ffmpeg_filters = val.to_string(),
                "blur weighting gaussian std dev" => {
                    if let Ok(x) = val.parse::<f32>() {
                        cfg.blur_weighting_gaussian_std_dev = x;
                    }
                }
                "blur weighting triangle reverse" => {
                    cfg.blur_weighting_triangle_reverse =
                        parse_bool(val, cfg.blur_weighting_triangle_reverse);
                }
                "blur weighting bound" => cfg.blur_weighting_bound = val.to_string(),
                "interpolation preset" | "interpolation tuning" => {
                    cfg.interpolation_preset = val.to_string();
                }
                "interpolation algorithm" => {
                    if let Ok(x) = val.parse::<u32>() {
                        cfg.interpolation_algorithm = x;
                    }
                }
                "interpolation mask area" => {
                    if let Ok(x) = val.parse::<u32>() {
                        cfg.interpolation_mask_area = x;
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

fn parse_bool(val: &str, default: bool) -> bool {
    match val.trim().to_lowercase().as_str() {
        "true" | "1" | "yes" | "si" => true,
        "false" | "0" | "no" => false,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializa_y_parsea_blur_cfg_v19() {
        let muestra = "\
[blur v1.9]
- blur
blur: true
blur amount: 1.9
blur output fps: 144
blur weighting: equal
- interpolation
interpolate: true
interpolated fps: 960
- rendering
quality: 20
deduplicate: true
preview: true
detailed filenames: true
- advanced rendering
gpu interpolation: true
gpu rendering: false
gpu type (nvidia/amd/intel): nvidia
video container: mp4
";
        let cfg = BlurConfig::from_cfg_str(muestra, true);
        assert!(cfg.enabled);
        assert!((cfg.blur_amount - 1.9).abs() < 0.001);
        assert_eq!(cfg.blur_output_fps, 144);
        assert_eq!(cfg.interpolated_fps, 960);
        assert_eq!(cfg.quality, 20);
        assert!(cfg.gpu_interpolation);
        assert!(!cfg.gpu_rendering);

        let generado = cfg.to_cfg_v19("mp4", Some(60.0), Some(18));
        assert!(generado.starts_with("[blur v1.9]\n"));
        assert!(generado.contains("preview: false"));
        assert!(generado.contains("detailed filenames: false"));
        assert!(generado.contains("blur output fps: 144")); // sync_fps_with_export es false tras cargar
    }

    #[test]
    fn blur_sincroniza_fps_y_calidad_con_exportacion() {
        let cfg = BlurConfig::default();
        assert!(!cfg.enabled); // Siempre opcional por defecto.
        let txt = cfg.to_cfg_v19("mkv", Some(120.0), Some(16));
        assert!(txt.contains("blur output fps: 120"));
        assert!(txt.contains("quality: 16"));
        assert!(txt.contains("video container: mkv"));
    }

    #[test]
    fn resuelve_resoluciones_y_algoritmos_escalado() {
        assert_eq!(ResolutionOverride::Original.resolve(640, 360), (640, 360));
        assert_eq!(ResolutionOverride::P480.resolve(640, 360), (854, 480));
        assert_eq!(ResolutionOverride::P1080.resolve(640, 360), (1920, 1080));
        assert_eq!(ResolutionOverride::P2160.resolve(640, 360), (3840, 2160));
        assert_eq!(ResolutionOverride::Scale2x.resolve(640, 360), (1280, 720));
        assert_eq!(ResolutionOverride::Vertical1080.resolve(1920, 1080), (1080, 1920));
        assert_eq!(ResolutionOverride::Custom(1600, 900).resolve(640, 360), (1600, 900));
        assert_eq!(ResolutionOverride::Custom(4, 99999).resolve(640, 360), (16, 4320));
        assert!(ScaleAlgorithm::Lanczos.ffmpeg_flags().contains("lanczos"));
        assert!(ScaleAlgorithm::Spline.ffmpeg_flags().contains("spline"));
        assert_eq!(ScaleAlgorithm::Bicubic.ffmpeg_flags(), "bicubic");
        assert_eq!(ScaleAlgorithm::Bilinear.ffmpeg_flags(), "bilinear");
    }
}
