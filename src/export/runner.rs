//! Ejecución en segundo plano del trabajo de exportación (FFmpeg + Blur opcional).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::export::blur_runner::run_blur_stage;
use crate::export::ffmpeg_builder::build_export_command;
use crate::model::{BlurConfig, ExportOptions, Project};
use crate::tools::{kill_process_tree, silent_command, ExternalTools};

/// Estado observable del progreso de exportación para mostrar en la interfaz gráfica.
#[derive(Debug, Clone)]
pub struct ExportProgress {
    pub stage: String,
    pub fraction: f32,
    pub logs: Vec<String>,
    pub finished: bool,
    pub error: Option<String>,
    pub output_path: Option<PathBuf>,
}

impl Default for ExportProgress {
    fn default() -> Self {
        Self {
            stage: "Preparando exportación...".into(),
            fraction: 0.0,
            logs: Vec::new(),
            finished: false,
            error: None,
            output_path: None,
        }
    }
}

impl ExportProgress {
    pub fn push_log(&mut self, msg: String) {
        self.logs.push(msg);
        // Limitar memoria del registro de logs en exportaciones largas.
        if self.logs.len() > 400 {
            let drain = self.logs.len() - 400;
            self.logs.drain(0..drain);
        }
    }
}

/// Manejador de un trabajo de exportación activo en un hilo secundario.
pub struct ExportJob {
    pub progress: Arc<Mutex<ExportProgress>>,
    cancel_flag: Arc<AtomicBool>,
}

impl ExportJob {
    /// Inicia la exportación en segundo plano con las opciones elegidas.
    pub fn start(
        tools: ExternalTools,
        project: Project,
        opts: ExportOptions,
        blur_cfg: BlurConfig,
    ) -> Self {
        let progress = Arc::new(Mutex::new(ExportProgress::default()));
        let cancel_flag = Arc::new(AtomicBool::new(false));

        let prog_clone = Arc::clone(&progress);
        let cancel_clone = Arc::clone(&cancel_flag);

        std::thread::spawn(move || {
            let result = run_export_pipeline(
                &tools,
                &project,
                &opts,
                &blur_cfg,
                &cancel_clone,
                &prog_clone,
            );
            if let Ok(mut st) = prog_clone.lock() {
                st.finished = true;
                match result {
                    Ok(out) => {
                        st.stage = "Exportación completada".into();
                        st.fraction = 1.0;
                        st.output_path = Some(out);
                    }
                    Err(err) => {
                        st.stage = "Exportación detenida".into();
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

    /// Solicita cancelar el trabajo de exportación en curso.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    /// Devuelve una copia instantánea del progreso actual.
    pub fn snapshot(&self) -> ExportProgress {
        self.progress
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

fn run_export_pipeline(
    tools: &ExternalTools,
    project: &Project,
    opts: &ExportOptions,
    blur_cfg: &BlurConfig,
    cancel_flag: &Arc<AtomicBool>,
    progress: &Arc<Mutex<ExportProgress>>,
) -> Result<PathBuf, String> {
    let ffmpeg = tools
        .ffmpeg_path
        .as_ref()
        .ok_or_else(|| "No se encontró FFmpeg. Verifica que exista blur/lib/ffmpeg/ffmpeg.exe.".to_string())?;

    let final_output = opts.output_path.clone();
    if final_output.as_os_str().is_empty() {
        return Err("Debes elegir un archivo de destino para guardar el video.".into());
    }
    if let Some(parent) = final_output.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    let use_blur = blur_cfg.enabled;
    if use_blur && !tools.has_blur() {
        return Err("Activaste Motion Blur pero no se encontró blur.exe.".into());
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let blur_temp_dir = if use_blur {
        let dir = std::env::temp_dir().join(format!("rustmux_preblur_{}_{ts}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("No se pudo crear carpeta temporal para Blur: {e}"))?;
        Some(dir)
    } else {
        None
    };
    let intermediate_path = blur_temp_dir.as_ref().map(|d| d.join("entrada.mp4"));

    let ffmpeg_out = intermediate_path.as_deref().unwrap_or(&final_output);
    let built = build_export_command(project, opts, blur_cfg, Some(ffmpeg_out), use_blur)?;

    if let Ok(mut st) = progress.lock() {
        st.stage = if use_blur {
            "Etapa 1/2: Renderizando composición con FFmpeg...".into()
        } else if built.used_stream_copy {
            "Guardando recorte rápido sin recodificar...".into()
        } else {
            "Renderizando video con FFmpeg...".into()
        };
        st.push_log(format!("FFmpeg: {}", ffmpeg.display()));
        st.push_log(format!("Salida temporal/final: {}", ffmpeg_out.display()));
    }

    let max_frac = if use_blur { 0.52 } else { 0.99 };
    let ff_res = run_ffmpeg_with_progress(
        ffmpeg,
        &built.args,
        built.total_duration,
        max_frac,
        cancel_flag,
        progress,
    );

    // Limpiar subtítulos temporales usados en FFmpeg.
    for tf in built.temp_files {
        let _ = std::fs::remove_file(tf);
    }

    if let Err(e) = ff_res {
        if let Some(ref dir) = blur_temp_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        return Err(e);
    }

    if let Some(ref ip) = intermediate_path {
        let export_fps = if opts.custom_fps_enabled {
            Some(opts.custom_fps)
        } else {
            Some(project.project_fps)
        };
        let export_crf = match opts.quality_mode {
            crate::model::QualityMode::Crf => Some(opts.crf),
            crate::model::QualityMode::BitrateKbps => None,
        };
        let blur_res = run_blur_stage(
            tools,
            blur_cfg,
            ip,
            &final_output,
            &opts.container,
            export_fps,
            export_crf,
            cancel_flag,
            progress,
        );
        if let Some(ref dir) = blur_temp_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        blur_res?;
    }

    Ok(final_output)
}

fn run_ffmpeg_with_progress(
    ffmpeg: &Path,
    args: &[String],
    total_duration: f64,
    max_fraction: f32,
    cancel_flag: &Arc<AtomicBool>,
    progress: &Arc<Mutex<ExportProgress>>,
) -> Result<(), String> {
    let mut child = silent_command(ffmpeg)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("No se pudo ejecutar FFmpeg: {e}"))?;

    let pid = child.id();

    let stdout_handle = child.stdout.take().map(|out| {
        let prog = Arc::clone(progress);
        let dur = total_duration.max(0.05);
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(val) = line.strip_prefix("out_time_us=") {
                    if let Ok(us) = val.trim().parse::<f64>() {
                        let secs = us / 1_000_000.0;
                        let ratio = (secs / dur).clamp(0.0, 1.0) as f32;
                        if let Ok(mut st) = prog.lock() {
                            st.fraction = ratio * max_fraction;
                        }
                    }
                } else if line.trim() == "progress=end" {
                    if let Ok(mut st) = prog.lock() {
                        st.fraction = max_fraction;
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
                        st.push_log(trimmed.to_string());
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
            return Err("Exportación cancelada por el usuario.".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(e) => return Err(format!("Error monitoreando FFmpeg: {e}")),
        }
    };

    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }

    if !status.success() {
        return Err(format!(
            "FFmpeg devolvió error ({status}). Revisa los logs de exportación."
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{probe_image, probe_media};
    use crate::model::{ExportRangeMode, Project};
    use crate::tools::silent_command;

    #[test]
    #[ignore = "Prueba E2E real con ffmpeg.exe y blur.exe incluidos en blur/"]
    fn e2e_exportacion_recorte_multipista_y_blur() {
        let tools = ExternalTools::discover();
        let ffmpeg = tools.ffmpeg_path.clone().expect("No se encontró ffmpeg.exe");
        assert!(tools.has_blur(), "No se encontró blur.exe");

        let work = std::env::temp_dir().join(format!("rustmux_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();

        let src_video = work.join("entrada.mp4");
        let src_audio = work.join("extra.wav");
        let src_img = work.join("logo.png");
        let out_copy = work.join("recorte_copy.mp4");
        let out_multi = work.join("multipista_60fps.mp4");
        let out_blur = work.join("salida_blur.mp4");

        // 1. Generar video sintético de 3 s (320x240 @ 30 fps) con tono de audio.
        let s1 = silent_command(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=3",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=3",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest",
                &src_video.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(s1.success(), "Fallo generando video de prueba");

        // 2. Generar audio adicional de 2 s.
        let s2 = silent_command(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "sine=frequency=880:duration=2",
                &src_audio.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(s2.success(), "Fallo generando audio de prueba");

        // 3. Generar imagen PNG con transparencia alfa.
        let img = image::RgbaImage::from_fn(120, 60, |x, y| {
            let a = if (x + y) % 2 == 0 { 220 } else { 150 };
            image::Rgba([255, 80, 40, a])
        });
        img.save(&src_img).unwrap();

        let v_info = probe_media(&ffmpeg, &src_video).unwrap();
        let a_info = probe_media(&ffmpeg, &src_audio).unwrap();
        let img_dims = probe_image(&src_img).unwrap();

        // A) Recorte rápido stream_copy A-B (0.5 s a 2.0 s).
        let mut proj_copy = Project::default();
        proj_copy.add_video_clip(0, v_info.clone(), Some(0.0));
        proj_copy.marker_a = Some(0.5);
        proj_copy.marker_b = Some(2.0);
        let mut opts_copy = ExportOptions::default();
        opts_copy.output_path = out_copy.clone();
        opts_copy.range_mode = ExportRangeMode::RangeAB;
        opts_copy.stream_copy = true;

        let job_a = ExportJob::start(tools.clone(), proj_copy, opts_copy, BlurConfig::default());
        let res_a = wait_job(&job_a);
        assert!(res_a.error.is_none(), "Error en recorte copy: {:?}", res_a.error);
        let info_copy = probe_media(&ffmpeg, &out_copy).unwrap();
        println!("Copy duration: {:.2}s, fps: {:.2}", info_copy.duration, info_copy.fps);
        assert!(info_copy.has_video && info_copy.duration >= 1.2 && info_copy.duration <= 2.5);

        // B) Exportación multipista: video + audio muteado + audio activo + foto + subtítulo + 60 fps + CRF 22.
        let mut proj_m = Project::default();
        proj_m.add_video_clip(0, v_info.clone(), Some(0.0));
        proj_m.add_audio_clip(0, a_info.clone(), Some(0.0));
        proj_m.audio_tracks[0].muted = true; // Pista muteada
        let a2 = proj_m.add_audio_track();
        proj_m.add_audio_clip(a2, a_info.clone(), Some(0.5)); // Pista activa
        proj_m.add_image_overlay(0, src_img.clone(), img_dims, 0.5, 1.5);
        proj_m.add_subtitle(0.2, 2.5, "Subtítulo E2E Español".into());

        let mut opts_m = ExportOptions::default();
        opts_m.output_path = out_multi.clone();
        opts_m.custom_fps_enabled = true;
        opts_m.custom_fps = 60.0;
        opts_m.crf = 22;

        let job_b = ExportJob::start(tools.clone(), proj_m, opts_m, BlurConfig::default());
        let res_b = wait_job(&job_b);
        if res_b.error.is_some() {
            println!("Logs multipista:\n{}", res_b.logs.join("\n"));
        }
        assert!(res_b.error.is_none(), "Error en multipista: {:?}", res_b.error);
        let info_m = probe_media(&ffmpeg, &out_multi).unwrap();
        println!(
            "Multipista duration: {:.2}s, fps: {:.2}, res: {}x{}, audio: {}",
            info_m.duration, info_m.fps, info_m.width, info_m.height, info_m.has_audio
        );
        assert!(info_m.has_video && info_m.has_audio);
        assert!((info_m.fps - 60.0).abs() < 0.5);
        assert!((info_m.duration - 3.0).abs() < 0.3);

        // C) Exportación con Blur opcional (clip corto de 1 s).
        let mut proj_b = Project::default();
        proj_b.add_video_clip(0, v_info, Some(0.0));
        proj_b.marker_a = Some(0.0);
        proj_b.marker_b = Some(1.0);
        let mut opts_b = ExportOptions::default();
        opts_b.output_path = out_blur.clone();
        opts_b.range_mode = ExportRangeMode::RangeAB;
        opts_b.custom_fps_enabled = true;
        opts_b.custom_fps = 60.0;
        let mut blur = BlurConfig::default();
        blur.enabled = true;
        blur.blur_amount = 0.8;
        blur.interpolated_fps = 120;
        blur.gpu_interpolation = true;
        blur.gpu_rendering = false;

        let job_c = ExportJob::start(tools, proj_b, opts_b, blur);
        let res_c = wait_job(&job_c);
        println!("Logs Blur:\n{}", res_c.logs.join("\n"));
        assert!(res_c.error.is_none(), "Error en etapa Blur: {:?}", res_c.error);
        let info_b = probe_media(&ffmpeg, &out_blur).unwrap();
        println!(
            "Blur duration: {:.2}s, fps: {:.2}, res: {}x{}",
            info_b.duration, info_b.fps, info_b.width, info_b.height
        );
        assert!(info_b.has_video && info_b.duration >= 0.7);

        let _ = std::fs::remove_dir_all(&work);
    }

    #[test]
    #[ignore = "Prueba E2E real de escalado a 1920x1080 con Lanczos y filtros de mejora"]
    fn e2e_escalado_y_mejora_calidad() {
        use crate::model::export_config::ScaleAlgorithm;
        use crate::model::ResolutionOverride;
        let tools = ExternalTools::discover();
        let ffmpeg = tools.ffmpeg_path.clone().expect("No se encontró ffmpeg.exe");

        let work = std::env::temp_dir().join(format!("rustmux_upscale_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();

        let src_video = work.join("entrada_360p.mp4");
        let out_1080p = work.join("salida_1080p.mp4");

        let s = silent_command(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=1",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                &src_video.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(s.success(), "Fallo generando video 360p de prueba");

        let v_info = probe_media(&ffmpeg, &src_video).unwrap();
        let mut proj = Project::default();
        proj.add_video_clip(0, v_info, Some(0.0));

        let mut opts = ExportOptions::default();
        opts.output_path = out_1080p.clone();
        opts.resolution = ResolutionOverride::P1080;
        opts.scale_algorithm = ScaleAlgorithm::Lanczos;
        opts.crf = 18;
        opts.enhance.enabled = true;
        opts.enhance.denoise = true;
        opts.enhance.sharpen_strength = 0.4;
        opts.enhance.deband = true;
        opts.enhance.contrast = 1.08;
        opts.enhance.saturation = 1.10;

        let job = ExportJob::start(tools, proj, opts, BlurConfig::default());
        let res = wait_job(&job);
        if res.error.is_some() {
            println!("Logs escalado:\n{}", res.logs.join("\n"));
        }
        assert!(res.error.is_none(), "Error en escalado 1080p: {:?}", res.error);

        let info_out = probe_media(&ffmpeg, &out_1080p).unwrap();
        println!(
            "Escalado E2E -> {}x{} @ {:.2} fps ({:.2}s)",
            info_out.width, info_out.height, info_out.fps, info_out.duration
        );
        assert_eq!(info_out.width, 1920);
        assert_eq!(info_out.height, 1080);

        let _ = std::fs::remove_dir_all(&work);
    }

    #[test]
    #[ignore = "Prueba E2E real de efectos de imagen y composición (PiP, blend, Chroma Key, filtros)"]
    fn e2e_efectos_imagen_y_composicion() {
        use crate::model::{BlendMode, CreativePreset};
        let tools = ExternalTools::discover();
        let ffmpeg = tools.ffmpeg_path.clone().expect("No se encontró ffmpeg.exe");

        let work = std::env::temp_dir().join(format!("rustmux_fx_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();

        let src_base = work.join("base.mp4");
        let src_green = work.join("verde.mp4");
        let src_img = work.join("sello.png");
        let out_fx = work.join("salida_efectos.mp4");

        let s1 = silent_command(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=2",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                &src_base.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(s1.success(), "Fallo generando video base");

        let s2 = silent_command(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "color=c=0x00ff00:size=320x180:rate=30:duration=1.5",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                &src_green.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(s2.success(), "Fallo generando video verde");

        let img = image::RgbaImage::from_fn(100, 60, |x, y| {
            image::Rgba([(x * 2) as u8, (y * 3) as u8, 220, 230])
        });
        img.save(&src_img).unwrap();

        let base_info = probe_media(&ffmpeg, &src_base).unwrap();
        let green_info = probe_media(&ffmpeg, &src_green).unwrap();
        let img_dims = probe_image(&src_img).unwrap();

        let mut proj = Project::default();
        proj.add_video_clip(0, base_info, Some(0.0));
        let v2 = proj.add_video_track();
        proj.add_video_clip(v2, green_info, Some(0.2));
        {
            let c2 = &mut proj.video_tracks[v2].clips[0];
            c2.scale = 0.4;
            c2.pos_x = 0.55;
            c2.pos_y = 0.05;
            c2.opacity = 0.85;
            c2.blend_mode = BlendMode::Screen;
            c2.flip_h = true;
            c2.chroma_key.enabled = true;
            c2.chroma_key.color = "#00ff00".to_string();
            c2.chroma_key.similarity = 0.18;
            c2.chroma_key.blend = 0.06;
        }
        proj.add_image_overlay(0, src_img, img_dims, 0.2, 1.5);
        {
            let ov = &mut proj.image_tracks[0].clips[0];
            ov.blend_mode = BlendMode::Multiply;
            ov.rotation = 90;
        }

        proj.image_effects.enabled = true;
        proj.image_effects.brightness = 0.06;
        proj.image_effects.contrast = 1.12;
        proj.image_effects.saturation = 1.15;
        proj.image_effects.hue = 10.0;
        proj.image_effects.temperature = 0.25;
        proj.image_effects.preset = CreativePreset::Cinematic;
        proj.image_effects.gaussian_blur = 1.5;
        proj.image_effects.vignette = 0.5;
        proj.image_effects.fade_in = 0.3;
        proj.image_effects.fade_out = 0.3;

        let mut opts = ExportOptions::default();
        opts.output_path = out_fx.clone();
        opts.include_effects = true;
        opts.crf = 20;

        let job = ExportJob::start(tools, proj, opts, BlurConfig::default());
        let res = wait_job(&job);
        if res.error.is_some() {
            println!("Logs efectos E2E:\n{}", res.logs.join("\n"));
        }
        assert!(res.error.is_none(), "Error en E2E efectos: {:?}", res.error);

        let info_out = probe_media(&ffmpeg, &out_fx).unwrap();
        println!(
            "Efectos E2E -> {}x{} @ {:.2} fps ({:.2}s)",
            info_out.width, info_out.height, info_out.fps, info_out.duration
        );
        assert!(info_out.has_video);
        assert_eq!(info_out.width, 640);
        assert_eq!(info_out.height, 360);
        assert!((info_out.duration - 2.0).abs() < 0.3);

        let _ = std::fs::remove_dir_all(&work);
    }

    fn wait_job(job: &ExportJob) -> ExportProgress {
        loop {
            let snap = job.snapshot();
            if snap.finished {
                return snap;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
