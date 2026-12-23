//! Construcción de argumentos FFmpeg para exportación multipista, recorte rápido y preview de audio.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    export_srt, generate_ass, make_even, BlendMode, BlurConfig, CreativePreset, ExportOptions,
    ExportRangeMode, Project, QualityMode, SubtitleExportMode, VideoCodec,
};

/// Comando FFmpeg listo para ejecutarse junto con los archivos temporales a limpiar después.
#[derive(Debug, Clone)]
pub struct BuiltFfmpegCommand {
    pub args: Vec<String>,
    pub temp_files: Vec<PathBuf>,
    pub total_duration: f64,
    pub used_stream_copy: bool,
}

/// Escapa una ruta de archivo para usarla dentro de filtros FFmpeg como `ass=filename='...'`.
pub fn escape_ffmpeg_filter_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "'\\''")
}

/// Determina el rango temporal `(inicio, fin)` a exportar según las opciones.
pub fn resolve_export_range(project: &Project, opts: &ExportOptions) -> Result<(f64, f64), String> {
    let total = project.total_duration();
    if total <= 0.01 {
        return Err("La línea de tiempo está vacía. Agrega al menos un video, audio o foto.".into());
    }
    match opts.range_mode {
        ExportRangeMode::FullProject => Ok((0.0, total)),
        ExportRangeMode::RangeAB => {
            let (a, b) = project
                .ab_range()
                .ok_or_else(|| "Para exportar un recorte debes marcar los puntos A y B.".to_string())?;
            let clamped_a = a.clamp(0.0, total);
            let clamped_b = b.clamp(0.0, total);
            if clamped_b - clamped_a < 0.05 {
                return Err("El rango entre A y B es demasiado corto.".into());
            }
            Ok((clamped_a, clamped_b))
        }
    }
}

/// Añade filtros de volteo y rotación (`hflip`, `vflip`, `transpose`) al vector indicado.
fn append_orientation_filters(parts: &mut Vec<String>, flip_h: bool, flip_v: bool, rotation: u16) {
    if flip_h {
        parts.push("hflip".to_string());
    }
    if flip_v {
        parts.push("vflip".to_string());
    }
    match rotation % 360 {
        90 => parts.push("transpose=1".to_string()),
        180 => {
            parts.push("hflip".to_string());
            parts.push("vflip".to_string());
        }
        270 => parts.push("transpose=2".to_string()),
        _ => {}
    }
}

/// Emite una cadena FFmpeg que compone una capa con `blend=all_mode=...` preservando alfa y posición `(px, py)`.
#[allow(clippy::too_many_arguments)]
fn emit_blend_composite(
    filter_parts: &mut Vec<String>,
    current_v: &str,
    layer_lbl: &str,
    out_lbl: &str,
    blend_mode: BlendMode,
    canvas_w: u32,
    canvas_h: u32,
    work_fps: f64,
    clip_len: f64,
    rel_start: f64,
    rel_end: f64,
    px: i32,
    py: i32,
    k: usize,
) {
    let mode = blend_mode.ffmpeg_mode();
    filter_parts.push(format!(
        "color=c=black@0.0:s={canvas_w}x{canvas_h}:r={work_fps:.3}:d={clip_len:.4},\
format=rgba,setpts=PTS-STARTPTS+{rel_start:.4}/TB[tc{k}]"
    ));
    filter_parts.push(format!(
        "[tc{k}][{layer_lbl}]overlay=x={px}:y={py}:format=auto:eof_action=pass,split=2[ov1_{k}][ov2_{k}]"
    ));
    filter_parts.push(format!("{current_v}split=2[b1_{k}][b2_{k}]"));
    filter_parts.push(format!("[ov1_{k}]format=gbrp[ovrgb_{k}]"));
    filter_parts.push(format!("[b1_{k}]format=gbrp[brgb_{k}]"));
    filter_parts.push(format!(
        "[ovrgb_{k}][brgb_{k}]blend=all_mode={mode}:eof_action=pass,format=rgba[bl_{k}]"
    ));
    filter_parts.push(format!("[ov2_{k}]alphaextract[mask_{k}]"));
    filter_parts.push(format!("[bl_{k}][mask_{k}]alphamerge[blm_{k}]"));
    filter_parts.push(format!(
        "[b2_{k}][blm_{k}]overlay=0:0:enable='between(t,{rel_start:.4},{rel_end:.4})':eof_action=pass[{out_lbl}]"
    ));
}

/// Comprueba si el proyecto y opciones permiten copia directa (`-c copy`) estilo Avidemux.
/// Devuelve `Ok(true)` si es posible, o `Ok(false)` / `Err(motivo)` explicando por qué no.
pub fn can_stream_copy(
    project: &Project,
    opts: &ExportOptions,
    blur: &BlurConfig,
) -> Result<(), String> {
    if blur.enabled {
        return Err("Blur está activado (requiere recodificación).".into());
    }
    if opts.custom_fps_enabled {
        return Err("Se eligió FPS personalizado (requiere recodificación).".into());
    }
    if !matches!(opts.resolution, crate::model::ResolutionOverride::Original) {
        return Err("Se eligió resolución personalizada (requiere recodificación).".into());
    }
    if opts.enhance.enabled {
        return Err("Mejora de calidad de video activada (requiere recodificación).".into());
    }
    if opts.include_effects && project.image_effects.is_active() {
        return Err("Hay efectos de imagen activos (requiere recodificación).".into());
    }
    let (start, end) = resolve_export_range(project, opts)?;

    // Verificar fotos activas.
    if opts.include_overlays {
        let has_img = project.image_tracks.iter().any(|t| {
            t.visible
                && t.clips
                    .iter()
                    .any(|c| c.timeline_end() > start + 0.01 && c.timeline_start < end - 0.01)
        });
        if has_img {
            return Err("Hay fotos superpuestas en el rango (requiere recodificación).".into());
        }
    }

    // Verificar subtítulos quemados activos.
    if opts.include_subtitles
        && project.subtitles_visible
        && opts.subtitle_mode == SubtitleExportMode::BurnIn
    {
        let has_sub = project
            .subtitles
            .iter()
            .any(|s| s.end > start + 0.01 && s.start < end - 0.01);
        if has_sub {
            return Err("Hay subtítulos quemados activos (requiere recodificación).".into());
        }
    }

    // Verificar pistas de audio adicionales activas.
    if opts.include_audio && !project.global_mute {
        let has_extra_audio = project.audio_tracks.iter().any(|t| {
            !t.muted
                && t.clips.iter().any(|c| {
                    !c.muted && c.timeline_end() > start + 0.01 && c.timeline_start < end - 0.01
                })
        });
        if has_extra_audio {
            return Err("Hay pistas de audio adicionales activas (requiere recodificación).".into());
        }
    }

    // Debe haber exactamente un clip de video visible que cubra el rango.
    let active_videos: Vec<_> = project
        .video_tracks
        .iter()
        .filter(|t| t.visible)
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.timeline_end() > start + 0.01 && c.timeline_start < end - 0.01)
        .collect();

    if active_videos.len() != 1 {
        return Err(
            "La copia directa solo admite exactamente 1 clip de video en el rango seleccionado."
                .into(),
        );
    }

    let clip = active_videos[0];
    if clip.timeline_start > start + 0.05 || clip.timeline_end() < end - 0.05 {
        return Err("El clip de video no cubre todo el rango A-B (requiere recodificación).".into());
    }
    if clip.has_custom_composition() {
        return Err("El clip de video tiene composición, fusión o chroma key aplicados.".into());
    }
    Ok(())
}

/// Genera un nombre único para archivos temporales en `%TEMP%`.
fn unique_temp_path(prefix: &str, ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("{prefix}_{pid}_{ts}.{ext}"))
}

/// Construye el comando completo de FFmpeg para exportar el proyecto o un recorte A-B.
pub fn build_export_command(
    project: &Project,
    opts: &ExportOptions,
    blur: &BlurConfig,
    output_override: Option<&Path>,
    intermediate_for_blur: bool,
) -> Result<BuiltFfmpegCommand, String> {
    let (range_start, range_end) = resolve_export_range(project, opts)?;
    let total_dur = (range_end - range_start).max(0.05);
    let out_path = output_override.unwrap_or(&opts.output_path);

    if out_path.as_os_str().is_empty() {
        return Err("Debes seleccionar una ruta de salida válida.".into());
    }

    // Modo copia directa sin recodificar (estilo Avidemux).
    if !intermediate_for_blur && opts.stream_copy {
        can_stream_copy(project, opts, blur)?;
        let clip = project
            .video_tracks
            .iter()
            .filter(|t| t.visible)
            .flat_map(|t| t.clips.iter())
            .find(|c| c.timeline_end() > range_start + 0.01 && c.timeline_start < range_end - 0.01)
            .ok_or_else(|| "No se encontró el clip de video para copia directa.".to_string())?;

        let seek = (clip.trim_in + (range_start - clip.timeline_start)).max(0.0);
        let mut args = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-ss".into(),
            format!("{seek:.4}"),
            "-i".into(),
            clip.path.to_string_lossy().to_string(),
            "-t".into(),
            format!("{total_dur:.4}"),
            "-c:v".into(),
            "copy".into(),
        ];

        let track_muted = project
            .video_tracks
            .iter()
            .find(|t| t.clips.iter().any(|c| c.id == clip.id))
            .is_some_and(|t| t.muted);

        if opts.include_audio && !project.global_mute && !track_muted && !clip.muted && clip.has_audio
        {
            args.push("-c:a".into());
            args.push("copy".into());
        } else {
            args.push("-an".into());
        }

        let ext = out_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "mp4" || ext == "mov" {
            args.push("-movflags".into());
            args.push("+faststart".into());
        }
        args.push("-progress".into());
        args.push("pipe:1".into());
        args.push("-nostats".into());
        args.push(out_path.to_string_lossy().to_string());

        return Ok(BuiltFfmpegCommand {
            args,
            temp_files: Vec::new(),
            total_duration: total_dur,
            used_stream_copy: true,
        });
    }

    // Modo composición multipista con `filter_complex`.
    let (raw_w, raw_h) = opts
        .resolution
        .resolve(project.canvas_width, project.canvas_height);
    let canvas_w = make_even(raw_w);
    let canvas_h = make_even(raw_h);
    let scale_flags = opts.scale_algorithm.ffmpeg_flags();
    let denoise_prefix = if opts.enhance.enabled && opts.enhance.denoise {
        "hqdn3d=1.5:1.5:3:3,"
    } else {
        ""
    };
    let base_fps = project.project_fps.clamp(1.0, 240.0);
    let final_fps = if !intermediate_for_blur && opts.custom_fps_enabled {
        opts.custom_fps.clamp(1.0, 240.0)
    } else {
        base_fps
    };
    let work_fps = base_fps.max(1.0);

    let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into()];
    let mut temp_files: Vec<PathBuf> = Vec::new();
    let mut filter_parts: Vec<String> = Vec::new();

    // Entrada 0: lienzo negro base con duración y FPS del proyecto.
    args.push("-f".into());
    args.push("lavfi".into());
    args.push("-i".into());
    args.push(format!(
        "color=c=black:s={canvas_w}x{canvas_h}:r={work_fps:.3}:d={total_dur:.4}"
    ));
    let mut next_input_idx: usize = 1;
    let mut current_v = "[0:v]".to_string();
    let mut v_step: usize = 0;

    // Recopilar flujos de audio que se mezclarán.
    let mut audio_inputs: Vec<(usize, f32, f64)> = Vec::new(); // (input_idx, volumen_total, rel_start)

    // 1. Pistas de video (de inferior a superior).
    for track in &project.video_tracks {
        if !track.visible && (track.muted || project.global_mute || !opts.include_audio) {
            continue;
        }
        for clip in &track.clips {
            let inter_start = clip.timeline_start.max(range_start);
            let inter_end = clip.timeline_end().min(range_end);
            if inter_end - inter_start < 0.02 {
                continue;
            }
            let rel_start = inter_start - range_start;
            let rel_end = inter_end - range_start;
            let clip_len = inter_end - inter_start;
            let clip_seek = (clip.trim_in + (inter_start - clip.timeline_start)).max(0.0);

            let input_idx = next_input_idx;
            next_input_idx += 1;

            args.push("-ss".into());
            args.push(format!("{clip_seek:.4}"));
            args.push("-t".into());
            args.push(format!("{clip_len:.4}"));
            args.push("-i".into());
            args.push(clip.path.to_string_lossy().to_string());

            if track.visible {
                let k = v_step;
                let scaled_lbl = format!("vs{k}");
                let out_lbl = format!("vo{k}");
                v_step += 1;

                if !clip.has_custom_composition() {
                    filter_parts.push(format!(
                        "[{input_idx}:v]{denoise_prefix}scale={canvas_w}:{canvas_h}:force_original_aspect_ratio=decrease:flags={scale_flags},\
pad={canvas_w}:{canvas_h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,\
setpts=PTS-STARTPTS+{rel_start:.4}/TB[{scaled_lbl}]"
                    ));
                    filter_parts.push(format!(
                        "{current_v}[{scaled_lbl}]overlay=0:0:enable='between(t,{rel_start:.4},{rel_end:.4})':eof_action=pass[{out_lbl}]"
                    ));
                } else {
                    let mut layer_filters: Vec<String> = Vec::new();
                    if opts.enhance.enabled && opts.enhance.denoise {
                        layer_filters.push("hqdn3d=1.5:1.5:3:3".to_string());
                    }
                    append_orientation_filters(
                        &mut layer_filters,
                        clip.flip_h,
                        clip.flip_v,
                        clip.rotation,
                    );

                    let is_fullscreen_rect = (clip.scale - 1.0).abs() <= 0.01
                        && clip.pos_x.abs() <= 0.001
                        && clip.pos_y.abs() <= 0.001;

                    let (px, py) = if is_fullscreen_rect {
                        layer_filters.push(format!(
                            "scale={canvas_w}:{canvas_h}:force_original_aspect_ratio=decrease:flags={scale_flags}"
                        ));
                        layer_filters.push("format=rgba".to_string());
                        layer_filters.push(format!(
                            "pad={canvas_w}:{canvas_h}:(ow-iw)/2:(oh-ih)/2:color=black@0.0"
                        ));
                        layer_filters.push("setsar=1".to_string());
                        (0, 0)
                    } else {
                        let tw =
                            make_even(((canvas_w as f32) * clip.scale.clamp(0.05, 2.0)).round() as u32);
                        let th =
                            make_even(((canvas_h as f32) * clip.scale.clamp(0.05, 2.0)).round() as u32);
                        layer_filters.push(format!(
                            "scale={tw}:{th}:force_original_aspect_ratio=decrease:flags={scale_flags}"
                        ));
                        layer_filters.push("setsar=1".to_string());
                        layer_filters.push("format=rgba".to_string());
                        (
                            ((canvas_w as f32) * clip.pos_x).round() as i32,
                            ((canvas_h as f32) * clip.pos_y).round() as i32,
                        )
                    };

                    if clip.chroma_key.enabled {
                        let hex = clip.chroma_key.ffmpeg_hex();
                        let sim = clip.chroma_key.similarity.clamp(0.01, 0.5);
                        let bl = clip.chroma_key.blend.clamp(0.0, 0.5);
                        layer_filters.push(format!("colorkey={hex}:{sim:.3}:{bl:.3}"));
                    }
                    if clip.opacity < 0.999 {
                        let alpha = clip.opacity.clamp(0.0, 1.0);
                        layer_filters.push(format!("colorchannelmixer=aa={alpha:.3}"));
                    }
                    layer_filters.push(format!("setpts=PTS-STARTPTS+{rel_start:.4}/TB"));

                    filter_parts.push(format!(
                        "[{input_idx}:v]{}[{scaled_lbl}]",
                        layer_filters.join(",")
                    ));

                    if clip.blend_mode == BlendMode::Normal {
                        filter_parts.push(format!(
                            "{current_v}[{scaled_lbl}]overlay=x={px}:y={py}:enable='between(t,{rel_start:.4},{rel_end:.4})':eof_action=pass[{out_lbl}]"
                        ));
                    } else {
                        emit_blend_composite(
                            &mut filter_parts,
                            &current_v,
                            &scaled_lbl,
                            &out_lbl,
                            clip.blend_mode,
                            canvas_w,
                            canvas_h,
                            work_fps,
                            clip_len,
                            rel_start,
                            rel_end,
                            px,
                            py,
                            k,
                        );
                    }
                }
                current_v = format!("[{out_lbl}]");
            }

            if opts.include_audio
                && !project.global_mute
                && clip.has_audio
                && !track.muted
                && !clip.muted
            {
                let vol = (clip.volume * track.volume * project.master_volume).clamp(0.0, 4.0);
                if vol > 0.001 {
                    audio_inputs.push((input_idx, vol, rel_start));
                }
            }
        }
    }

    // 2. Fotos / imágenes superpuestas.
    if opts.include_overlays {
        for track in &project.image_tracks {
            if !track.visible {
                continue;
            }
            for ov in &track.clips {
                let inter_start = ov.timeline_start.max(range_start);
                let inter_end = ov.timeline_end().min(range_end);
                if inter_end - inter_start < 0.02 {
                    continue;
                }
                let rel_start = inter_start - range_start;
                let rel_end = inter_end - range_start;
                let clip_len = inter_end - inter_start;

                let input_idx = next_input_idx;
                next_input_idx += 1;

                args.push("-loop".into());
                args.push("1".into());
                args.push("-framerate".into());
                args.push(format!("{work_fps:.3}"));
                args.push("-t".into());
                args.push(format!("{clip_len:.4}"));
                args.push("-i".into());
                args.push(ov.path.to_string_lossy().to_string());

                let (tw_f, _th_f) = ov.rendered_size(canvas_w, canvas_h);
                let tw = make_even(tw_f.round() as u32);
                let px = ((canvas_w as f32) * ov.pos_x).round() as i32;
                let py = ((canvas_h as f32) * ov.pos_y).round() as i32;
                let alpha = ov.opacity.clamp(0.0, 1.0);

                let k = v_step;
                let scaled_lbl = format!("is{k}");
                let out_lbl = format!("io{k}");
                v_step += 1;

                let mut ov_filters: Vec<String> = Vec::new();
                append_orientation_filters(&mut ov_filters, ov.flip_h, ov.flip_v, ov.rotation);
                ov_filters.push(format!("scale={tw}:-2:flags=lanczos"));
                ov_filters.push("format=rgba".to_string());
                if ov.chroma_key.enabled {
                    let hex = ov.chroma_key.ffmpeg_hex();
                    let sim = ov.chroma_key.similarity.clamp(0.01, 0.5);
                    let bl = ov.chroma_key.blend.clamp(0.0, 0.5);
                    ov_filters.push(format!("colorkey={hex}:{sim:.3}:{bl:.3}"));
                }
                if alpha < 0.999 {
                    ov_filters.push(format!("colorchannelmixer=aa={alpha:.3}"));
                }
                ov_filters.push(format!("setpts=PTS-STARTPTS+{rel_start:.4}/TB"));

                filter_parts.push(format!(
                    "[{input_idx}:v]{}[{scaled_lbl}]",
                    ov_filters.join(",")
                ));

                if ov.blend_mode == BlendMode::Normal {
                    filter_parts.push(format!(
                        "{current_v}[{scaled_lbl}]overlay=x={px}:y={py}:enable='between(t,{rel_start:.4},{rel_end:.4})':eof_action=pass[{out_lbl}]"
                    ));
                } else {
                    emit_blend_composite(
                        &mut filter_parts,
                        &current_v,
                        &scaled_lbl,
                        &out_lbl,
                        ov.blend_mode,
                        canvas_w,
                        canvas_h,
                        work_fps,
                        clip_len,
                        rel_start,
                        rel_end,
                        px,
                        py,
                        k,
                    );
                }
                current_v = format!("[{out_lbl}]");
            }
        }
    }

    // 3. Pistas de audio independientes.
    if opts.include_audio && !project.global_mute {
        for track in &project.audio_tracks {
            if track.muted {
                continue;
            }
            for clip in &track.clips {
                if clip.muted {
                    continue;
                }
                let inter_start = clip.timeline_start.max(range_start);
                let inter_end = clip.timeline_end().min(range_end);
                if inter_end - inter_start < 0.02 {
                    continue;
                }
                let rel_start = inter_start - range_start;
                let clip_len = inter_end - inter_start;
                let clip_seek = (clip.trim_in + (inter_start - clip.timeline_start)).max(0.0);
                let vol = (clip.volume * track.volume * project.master_volume).clamp(0.0, 4.0);
                if vol <= 0.001 {
                    continue;
                }

                let input_idx = next_input_idx;
                next_input_idx += 1;
                args.push("-ss".into());
                args.push(format!("{clip_seek:.4}"));
                args.push("-t".into());
                args.push(format!("{clip_len:.4}"));
                args.push("-i".into());
                args.push(clip.path.to_string_lossy().to_string());
                audio_inputs.push((input_idx, vol, rel_start));
            }
        }
    }

    // 3a. Efectos globales de imagen (orientación, color, preset creativo, desenfoque, viñeta, fundidos).
    if opts.include_effects && project.image_effects.is_active() {
        let fx = &project.image_effects;
        let mut fx_filters: Vec<String> = Vec::new();

        append_orientation_filters(&mut fx_filters, fx.flip_h, fx.flip_v, fx.rotation);
        let rot = fx.rotation % 360;
        if rot == 90 || rot == 270 {
            fx_filters.push(format!(
                "scale={canvas_w}:{canvas_h}:force_original_aspect_ratio=decrease:flags={scale_flags}"
            ));
            fx_filters.push(format!(
                "pad={canvas_w}:{canvas_h}:(ow-iw)/2:(oh-ih)/2:color=black"
            ));
            fx_filters.push("setsar=1".to_string());
        }

        if fx.brightness.abs() > 0.005
            || (fx.contrast - 1.0).abs() > 0.005
            || (fx.saturation - 1.0).abs() > 0.005
            || (fx.gamma - 1.0).abs() > 0.005
        {
            let b = fx.brightness.clamp(-0.5, 0.5);
            let c = fx.contrast.clamp(0.5, 2.0);
            let s = fx.saturation.clamp(0.0, 2.5);
            let g = fx.gamma.clamp(0.5, 2.0);
            fx_filters.push(format!(
                "eq=brightness={b:.3}:contrast={c:.3}:saturation={s:.3}:gamma={g:.3}"
            ));
        }
        if fx.hue.abs() > 0.5 {
            let h = fx.hue.clamp(-180.0, 180.0);
            fx_filters.push(format!("hue=h={h:.1}"));
        }
        if fx.temperature.abs() > 0.01 {
            let r = fx.temperature.clamp(-1.0, 1.0) * 0.25;
            let b = -r;
            fx_filters.push(format!(
                "colorbalance=rs={r:.3}:rm={r:.3}:rh={r:.3}:bs={b:.3}:bm={b:.3}:bh={b:.3}"
            ));
        }

        match fx.preset {
            CreativePreset::None => {}
            CreativePreset::BlackAndWhite => fx_filters.push("hue=s=0".to_string()),
            CreativePreset::Sepia => fx_filters.push(
                "format=rgb24,colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131,format=yuv420p"
                    .to_string(),
            ),
            CreativePreset::Cinematic => fx_filters.push(
                "eq=contrast=1.12:saturation=0.90,colorbalance=rs=-0.04:bs=0.06:rm=0.02:rh=0.05:bh=-0.04"
                    .to_string(),
            ),
            CreativePreset::Cool => fx_filters.push(
                "colorbalance=rs=-0.08:rm=-0.06:rh=-0.05:bs=0.10:bm=0.08:bh=0.06".to_string(),
            ),
            CreativePreset::Warm => fx_filters.push(
                "colorbalance=rs=0.08:rm=0.08:rh=0.06:bs=-0.08:bm=-0.06:bh=-0.05".to_string(),
            ),
            CreativePreset::Negative => fx_filters.push("format=yuv420p,negate".to_string()),
            CreativePreset::EdgeDetect => {
                fx_filters.push("format=yuv420p,edgedetect=low=0.1:high=0.3:mode=colormix".to_string())
            }
        }

        if fx.gaussian_blur > 0.05 {
            let sigma = fx.gaussian_blur.clamp(0.1, 20.0);
            fx_filters.push(format!("gblur=sigma={sigma:.2}"));
        }
        if fx.vignette > 0.01 {
            let angle = 0.25 + fx.vignette.clamp(0.0, 1.0) * 1.15;
            fx_filters.push(format!("vignette=angle={angle:.3}"));
        }
        if fx.fade_in > 0.01 {
            let d = (fx.fade_in as f64).min(total_dur);
            fx_filters.push(format!("fade=t=in:st=0:d={d:.3}"));
        }
        if fx.fade_out > 0.01 {
            let d = (fx.fade_out as f64).min(total_dur);
            let st = (total_dur - d).max(0.0);
            fx_filters.push(format!("fade=t=out:st={st:.3}:d={d:.3}"));
        }

        if !fx_filters.is_empty() {
            let fx_lbl = format!("vfx{v_step}");
            v_step += 1;
            filter_parts.push(format!(
                "{current_v}format=yuv420p,{}[{fx_lbl}]",
                fx_filters.join(",")
            ));
            current_v = format!("[{fx_lbl}]");
        }
    }

    // 3b. Mejora visual opcional (nitidez CAS, deband, contraste/saturación) antes de subtítulos.
    if opts.enhance.enabled {
        let mut enh_filters: Vec<String> = Vec::new();
        if opts.enhance.sharpen_strength > 0.01 {
            let s = opts.enhance.sharpen_strength.clamp(0.0, 1.0);
            enh_filters.push(format!("cas=strength={s:.2}"));
        }
        if opts.enhance.deband {
            enh_filters.push("deband".to_string());
        }
        if (opts.enhance.contrast - 1.0).abs() > 0.01
            || (opts.enhance.saturation - 1.0).abs() > 0.01
        {
            let c = opts.enhance.contrast.clamp(0.5, 2.0);
            let sat = opts.enhance.saturation.clamp(0.5, 2.0);
            enh_filters.push(format!("eq=contrast={c:.2}:saturation={sat:.2}"));
        }
        if !enh_filters.is_empty() {
            let enh_lbl = format!("venh{v_step}");
            v_step += 1;
            filter_parts.push(format!(
                "{current_v}format=yuv420p,{}[{enh_lbl}]",
                enh_filters.join(",")
            ));
            current_v = format!("[{enh_lbl}]");
        }
    }

    // 4. Subtítulos (quemados ASS o pista blanda SRT).
    let mut soft_sub_input_idx: Option<usize> = None;
    if opts.include_subtitles && project.subtitles_visible {
        let has_subs_in_range = project
            .subtitles
            .iter()
            .any(|s| s.end > range_start + 0.01 && s.start < range_end - 0.01);

        if has_subs_in_range {
            if opts.subtitle_mode == SubtitleExportMode::BurnIn || intermediate_for_blur {
                let ass_content = generate_ass(
                    &project.subtitles,
                    &project.subtitle_style,
                    canvas_w,
                    canvas_h,
                    range_start,
                    total_dur,
                );
                let ass_path = unique_temp_path("rustmux_subs", "ass");
                std::fs::write(&ass_path, ass_content).map_err(|e| {
                    format!("No se pudo escribir el archivo temporal de subtítulos ASS: {e}")
                })?;
                let escaped = escape_ffmpeg_filter_path(&ass_path);
                let sub_lbl = format!("vsub{v_step}");
                let _ = v_step;
                filter_parts.push(format!("{current_v}ass=filename='{escaped}'[{sub_lbl}]"));
                current_v = format!("[{sub_lbl}]");
                temp_files.push(ass_path);
            } else {
                let srt_content = export_srt(&project.subtitles, range_start, Some(total_dur));
                let srt_path = unique_temp_path("rustmux_subs", "srt");
                std::fs::write(&srt_path, srt_content).map_err(|e| {
                    format!("No se pudo escribir el archivo temporal de subtítulos SRT: {e}")
                })?;
                let input_idx = next_input_idx;
                let _ = input_idx;
                args.push("-i".into());
                args.push(srt_path.to_string_lossy().to_string());
                soft_sub_input_idx = Some(input_idx);
                temp_files.push(srt_path);
            }
        }
    }

    // Salida final de video: aplicar FPS deseado y formato YUV420P.
    filter_parts.push(format!(
        "{current_v}fps={final_fps:.3},format=yuv420p[vout]"
    ));

    // Cadena de mezcla de audio.
    let mut has_audio_out = false;
    if !audio_inputs.is_empty() {
        has_audio_out = true;
        if audio_inputs.len() == 1 {
            let (idx, vol, rel_start) = audio_inputs[0];
            let delay_ms = (rel_start * 1000.0).round() as u64;
            let delay_part = if delay_ms > 0 {
                format!(",adelay={delay_ms}|{delay_ms}")
            } else {
                String::new()
            };
            filter_parts.push(format!(
                "[{idx}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,\
volume={vol:.4}{delay_part},apad=whole_dur={total_dur:.4},atrim=0:{total_dur:.4},asetpts=PTS-STARTPTS[aout]"
            ));
        } else {
            let mut mix_labels = String::new();
            for (k, (idx, vol, rel_start)) in audio_inputs.iter().enumerate() {
                let delay_ms = (rel_start * 1000.0).round() as u64;
                let delay_part = if delay_ms > 0 {
                    format!(",adelay={delay_ms}|{delay_ms}")
                } else {
                    String::new()
                };
                filter_parts.push(format!(
                    "[{idx}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,\
volume={vol:.4}{delay_part},apad=whole_dur={total_dur:.4},atrim=0:{total_dur:.4},asetpts=PTS-STARTPTS[a{k}]"
                ));
                mix_labels.push_str(&format!("[a{k}]"));
            }
            let n = audio_inputs.len();
            filter_parts.push(format!(
                "{mix_labels}amix=inputs={n}:duration=first:dropout_transition=0:normalize=0[aout]"
            ));
        }
    }

    args.push("-filter_complex".into());
    args.push(filter_parts.join(";"));
    args.push("-map".into());
    args.push("[vout]".into());

    if has_audio_out {
        args.push("-map".into());
        args.push("[aout]".into());
    } else {
        args.push("-an".into());
    }

    let ext = out_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4")
        .to_lowercase();

    if let Some(sub_idx) = soft_sub_input_idx {
        args.push("-map".into());
        args.push(format!("{sub_idx}:0"));
        args.push("-c:s".into());
        if ext == "mp4" || ext == "mov" {
            args.push("mov_text".into());
        } else {
            args.push("srt".into());
        }
    }

    // Configuración de códec y calidad.
    if intermediate_for_blur {
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "fast".into(),
            "-crf".into(),
            "14".into(),
        ]);
        if has_audio_out {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
    } else {
        let codec_name = opts.codec.ffmpeg_name();
        args.push("-c:v".into());
        args.push(codec_name.into());

        match opts.quality_mode {
            QualityMode::Crf => {
                let crf = opts.crf.clamp(0, 51);
                match opts.codec {
                    VideoCodec::H264Cpu | VideoCodec::H265Cpu => {
                        args.extend([
                            "-preset".into(),
                            "medium".into(),
                            "-crf".into(),
                            crf.to_string(),
                        ]);
                    }
                    VideoCodec::H264Nvenc | VideoCodec::H265Nvenc => {
                        args.extend([
                            "-preset".into(),
                            "p4".into(),
                            "-rc".into(),
                            "vbr".into(),
                            "-cq".into(),
                            crf.to_string(),
                            "-b:v".into(),
                            "0".into(),
                        ]);
                    }
                    VideoCodec::Vp9 => {
                        args.extend([
                            "-crf".into(),
                            crf.to_string(),
                            "-b:v".into(),
                            "0".into(),
                        ]);
                    }
                }
            }
            QualityMode::BitrateKbps => {
                let br = format!("{}k", opts.bitrate_kbps.max(100));
                args.extend(["-b:v".into(), br]);
            }
        }

        if has_audio_out {
            if ext == "webm" {
                args.extend([
                    "-c:a".into(),
                    "libopus".into(),
                    "-b:a".into(),
                    "160k".into(),
                ]);
            } else {
                args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
            }
        }
    }

    if ext == "mp4" || ext == "mov" {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.extend([
        "-t".into(),
        format!("{total_dur:.4}"),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        out_path.to_string_lossy().to_string(),
    ]);

    Ok(BuiltFfmpegCommand {
        args,
        temp_files,
        total_duration: total_dur,
        used_stream_copy: false,
    })
}

/// Construye argumentos FFmpeg para previsualizar el audio mezclado en vivo desde `start_time`.
/// Devuelve `None` si está muteado globalmente o no hay pistas de audio activas desde ese punto.
#[allow(dead_code)]
pub fn build_audio_preview_args(
    project: &Project,
    start_time: f64,
    sample_rate: u32,
    channels: u16,
) -> Option<Vec<String>> {
    if project.global_mute || project.master_volume <= 0.001 {
        return None;
    }
    let total = project.total_duration();
    if start_time >= total - 0.02 {
        return None;
    }
    let rem_dur = (total - start_time).max(0.1);

    let mut args = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    let mut filter_parts = Vec::new();
    let mut active_sources: Vec<(usize, f32, f64)> = Vec::new();
    let mut next_idx: usize = 0;

    // Audio embebido en clips de video no muteados.
    for track in &project.video_tracks {
        if track.muted {
            continue;
        }
        for clip in &track.clips {
            if !clip.has_audio || clip.muted {
                continue;
            }
            if clip.timeline_end() <= start_time + 0.01 {
                continue;
            }
            let inter_start = clip.timeline_start.max(start_time);
            let inter_end = clip.timeline_end();
            let rel_start = inter_start - start_time;
            let clip_len = inter_end - inter_start;
            let seek = (clip.trim_in + (inter_start - clip.timeline_start)).max(0.0);
            let vol = (clip.volume * track.volume * project.master_volume).clamp(0.0, 4.0);
            if vol <= 0.001 {
                continue;
            }

            let idx = next_idx;
            next_idx += 1;
            args.extend([
                "-ss".into(),
                format!("{seek:.4}"),
                "-t".into(),
                format!("{clip_len:.4}"),
                "-i".into(),
                clip.path.to_string_lossy().to_string(),
            ]);
            active_sources.push((idx, vol, rel_start));
        }
    }

    // Pistas de audio independientes no muteadas.
    for track in &project.audio_tracks {
        if track.muted {
            continue;
        }
        for clip in &track.clips {
            if clip.muted {
                continue;
            }
            if clip.timeline_end() <= start_time + 0.01 {
                continue;
            }
            let inter_start = clip.timeline_start.max(start_time);
            let inter_end = clip.timeline_end();
            let rel_start = inter_start - start_time;
            let clip_len = inter_end - inter_start;
            let seek = (clip.trim_in + (inter_start - clip.timeline_start)).max(0.0);
            let vol = (clip.volume * track.volume * project.master_volume).clamp(0.0, 4.0);
            if vol <= 0.001 {
                continue;
            }

            let idx = next_idx;
            next_idx += 1;
            args.extend([
                "-ss".into(),
                format!("{seek:.4}"),
                "-t".into(),
                format!("{clip_len:.4}"),
                "-i".into(),
                clip.path.to_string_lossy().to_string(),
            ]);
            active_sources.push((idx, vol, rel_start));
        }
    }

    if active_sources.is_empty() {
        return None;
    }

    let ch_layout = if channels <= 1 { "mono" } else { "stereo" };
    if active_sources.len() == 1 {
        let (idx, vol, rel_start) = active_sources[0];
        let delay_ms = (rel_start * 1000.0).round() as u64;
        let delay_part = if delay_ms > 0 {
            format!(",adelay={delay_ms}|{delay_ms}")
        } else {
            String::new()
        };
        filter_parts.push(format!(
            "[{idx}:a]aresample={sample_rate},aformat=sample_fmts=flt:channel_layouts={ch_layout},\
volume={vol:.4}{delay_part},apad=whole_dur={rem_dur:.4},atrim=0:{rem_dur:.4}[aout]"
        ));
    } else {
        let mut labels = String::new();
        for (k, (idx, vol, rel_start)) in active_sources.iter().enumerate() {
            let delay_ms = (rel_start * 1000.0).round() as u64;
            let delay_part = if delay_ms > 0 {
                format!(",adelay={delay_ms}|{delay_ms}")
            } else {
                String::new()
            };
            filter_parts.push(format!(
                "[{idx}:a]aresample={sample_rate},aformat=sample_fmts=flt:channel_layouts={ch_layout},\
volume={vol:.4}{delay_part},apad=whole_dur={rem_dur:.4},atrim=0:{rem_dur:.4}[a{k}]"
            ));
            labels.push_str(&format!("[a{k}]"));
        }
        let n = active_sources.len();
        filter_parts.push(format!(
            "{labels}amix=inputs={n}:duration=first:dropout_transition=0:normalize=0[aout]"
        ));
    }

    args.extend([
        "-filter_complex".into(),
        filter_parts.join(";"),
        "-map".into(),
        "[aout]".into(),
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        sample_rate.to_string(),
        "-ac".into(),
        channels.max(1).min(2).to_string(),
        "pipe:1".into(),
    ]);

    Some(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaInfo;

    fn video_dummy(nombre: &str, dur: f64) -> MediaInfo {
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

    fn audio_dummy(nombre: &str, dur: f64) -> MediaInfo {
        MediaInfo {
            path: PathBuf::from(nombre),
            duration: dur,
            width: 0,
            height: 0,
            fps: 0.0,
            has_video: false,
            has_audio: true,
        }
    }

    #[test]
    fn escapa_rutas_windows_para_filtros_ffmpeg() {
        let p = Path::new(r"C:\Temp\mi'carpeta\sub.ass");
        let esc = escape_ffmpeg_filter_path(p);
        assert_eq!(esc, r"C\:/Temp/mi'\''carpeta/sub.ass");
    }

    #[test]
    fn construye_filter_complex_multipista_completo() {
        let mut proj = Project::default();
        proj.add_video_clip(0, video_dummy("v1.mp4", 6.0), Some(0.0));
        let v2 = proj.add_video_track();
        proj.add_video_clip(v2, video_dummy("v2.mp4", 3.0), Some(1.0));
        proj.video_tracks[v2].clips[0].scale = 0.3;

        proj.add_audio_clip(0, audio_dummy("muteado.mp3", 4.0), Some(0.0));
        proj.audio_tracks[0].muted = true;
        let a2 = proj.add_audio_track();
        proj.add_audio_clip(a2, audio_dummy("musica.mp3", 5.0), Some(0.5));

        proj.add_image_overlay(0, PathBuf::from("logo.png"), (200, 100), 1.0, 2.0);
        proj.add_subtitle(1.0, 3.0, "Subtítulo de prueba".into());

        let mut opts = ExportOptions::default();
        opts.output_path = PathBuf::from("salida.mp4");
        opts.custom_fps_enabled = true;
        opts.custom_fps = 60.0;
        opts.crf = 21;

        let blur = BlurConfig::default();
        assert!(can_stream_copy(&proj, &opts, &blur).is_err());

        let cmd = build_export_command(&proj, &opts, &blur, None, false).unwrap();
        let joined = cmd.args.join(" ");
        assert!(joined.contains("fps=60.000"));
        assert!(joined.contains("-crf 21"));
        assert!(joined.contains("ass=filename="));
        assert!(joined.contains("amix=inputs=3")); // v1 + v2 + musica (muteado excluido)
        assert!(joined.contains("logo.png"));
        assert!(!joined.contains("muteado.mp3"));

        for tf in cmd.temp_files {
            let _ = std::fs::remove_file(tf);
        }
    }

    #[test]
    fn aplica_escalado_lanczos_y_filtros_de_mejora() {
        use crate::model::export_config::ScaleAlgorithm;
        use crate::model::ResolutionOverride;
        let mut proj = Project::default();
        proj.add_video_clip(0, video_dummy("baja_res.mp4", 4.0), Some(0.0));

        let mut opts = ExportOptions::default();
        opts.output_path = PathBuf::from("upscaled_1080p.mp4");
        opts.resolution = ResolutionOverride::P1080;
        opts.scale_algorithm = ScaleAlgorithm::Lanczos;
        opts.enhance.enabled = true;
        opts.enhance.denoise = true;
        opts.enhance.sharpen_strength = 0.45;
        opts.enhance.deband = true;
        opts.enhance.contrast = 1.12;
        opts.enhance.saturation = 1.18;

        let blur = BlurConfig::default();
        assert!(can_stream_copy(&proj, &opts, &blur).is_err());

        let cmd = build_export_command(&proj, &opts, &blur, None, false).unwrap();
        let joined = cmd.args.join(" ");
        assert!(joined.contains("scale=1920:1080"));
        assert!(joined.contains("flags=lanczos+accurate_rnd+full_chroma_int"));
        assert!(joined.contains("hqdn3d=1.5:1.5:3:3"));
        assert!(joined.contains("cas=strength=0.45"));
        assert!(joined.contains("deband"));
        assert!(joined.contains("eq=contrast=1.12:saturation=1.18"));
    }

    #[test]
    fn aplica_efectos_imagen_y_composicion_en_ffmpeg() {
        let mut proj = Project::default();
        proj.add_video_clip(0, video_dummy("base.mp4", 4.0), Some(0.0));
        let v2 = proj.add_video_track();
        proj.add_video_clip(v2, video_dummy("capa.mp4", 2.0), Some(0.5));
        let c2 = &mut proj.video_tracks[v2].clips[0];
        c2.scale = 0.5;
        c2.pos_x = 0.4;
        c2.pos_y = 0.1;
        c2.blend_mode = BlendMode::Screen;
        c2.chroma_key.enabled = true;
        c2.chroma_key.color = "#00ff00".to_string();
        c2.chroma_key.similarity = 0.2;
        c2.chroma_key.blend = 0.05;

        proj.image_effects.enabled = true;
        proj.image_effects.brightness = 0.1;
        proj.image_effects.contrast = 1.15;
        proj.image_effects.saturation = 1.25;
        proj.image_effects.hue = 15.0;
        proj.image_effects.temperature = 0.4;
        proj.image_effects.gaussian_blur = 2.0;
        proj.image_effects.vignette = 0.5;
        proj.image_effects.flip_h = true;
        proj.image_effects.rotation = 90;
        proj.image_effects.fade_in = 0.4;
        proj.image_effects.fade_out = 0.5;

        let mut opts = ExportOptions::default();
        opts.output_path = PathBuf::from("salida_fx.mp4");
        let blur = BlurConfig::default();

        assert!(can_stream_copy(&proj, &opts, &blur).is_err());

        let cmd = build_export_command(&proj, &opts, &blur, None, false).unwrap();
        let joined = cmd.args.join(" ");
        assert!(joined.contains("colorkey=0x00ff00:0.200:0.050"));
        assert!(joined.contains("blend=all_mode=screen"));
        assert!(joined.contains("eq=brightness=0.100:contrast=1.150:saturation=1.250:gamma=1.000"));
        assert!(joined.contains("hue=h=15.0"));
        assert!(joined.contains("colorbalance="));
        assert!(joined.contains("gblur=sigma=2.00"));
        assert!(joined.contains("vignette=angle="));
        assert!(joined.contains("hflip"));
        assert!(joined.contains("transpose=1"));
        assert!(joined.contains("fade=t=in:st=0:d=0.400"));
        assert!(joined.contains("fade=t=out:st=3.500:d=0.500"));

        // Con include_effects = false los filtros globales no deben aplicarse.
        opts.include_effects = false;
        let cmd_no_fx = build_export_command(&proj, &opts, &blur, None, false).unwrap();
        let joined_no_fx = cmd_no_fx.args.join(" ");
        assert!(!joined_no_fx.contains("gblur=sigma="));
        assert!(!joined_no_fx.contains("vignette=angle="));
        assert!(!joined_no_fx.contains("fade=t=in:"));
    }
}
