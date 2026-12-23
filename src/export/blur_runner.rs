//! Ejecución opcional de `blur.exe` (Blur v1.9) como etapa de posprocesamiento.
//!
//! Nota técnica: el binario `blur.exe` v1.9 incluido presenta un bug al pasar `-c <ruta>` junto
//! con `-o <ruta>` (confunde el archivo de salida con la ruta de configuración). Por ello,
//! colocamos `.blur-config.cfg` en el mismo directorio temporal que el video de entrada y
//! ejecutamos `blur.exe -i <in> -o <out> -n -p -v` sin `-c`, logrando una integración confiable
//! sin modificar la carpeta del usuario ni `blur/.blur-config.cfg`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::export::runner::ExportProgress;
use crate::model::BlurConfig;
use crate::tools::{kill_process_tree, silent_command, ExternalTools};

/// Elimina el prefijo `\\?\` de `canonicalize()` en Windows para compatibilidad con VapourSynth/FFmpeg.
fn clean_windows_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Genera el contenido final `.blur-config.cfg` asegurando modo headless (`preview: false`).
fn build_blur_cfg_content(
    blur_cfg: &BlurConfig,
    container: &str,
    export_fps: Option<f64>,
    export_crf: Option<u32>,
) -> Result<String, String> {
    if blur_cfg.use_custom_cfg_file {
        let Some(ref custom_path) = blur_cfg.custom_cfg_path else {
            return Err(
                "Seleccionaste usar un archivo .cfg personalizado, pero no elegiste ninguno.".into(),
            );
        };
        let raw = std::fs::read_to_string(custom_path).map_err(|e| {
            format!(
                "No se pudo leer el archivo de configuración de Blur {}: {e}",
                custom_path.display()
            )
        })?;
        let mut parsed = BlurConfig::from_cfg_str(&raw, true);
        parsed.sync_fps_with_export = false;
        parsed.sync_quality_with_export = false;
        Ok(parsed.to_cfg_v19(container, export_fps, export_crf))
    } else {
        Ok(blur_cfg.to_cfg_v19(container, export_fps, export_crf))
    }
}

/// Ejecuta `blur.exe` sobre `input_path` y guarda el resultado en `output_path`.
/// `input_path` debe residir en un directorio temporal dedicado para escribir allí `.blur-config.cfg`.
pub fn run_blur_stage(
    tools: &ExternalTools,
    blur_cfg: &BlurConfig,
    input_path: &Path,
    output_path: &Path,
    container: &str,
    export_fps: Option<f64>,
    export_crf: Option<u32>,
    cancel_flag: &Arc<AtomicBool>,
    progress: &Arc<Mutex<ExportProgress>>,
) -> Result<(), String> {
    let blur_exe = tools
        .blur_exe_path
        .as_ref()
        .ok_or_else(|| "No se encontró blur.exe en el directorio del proyecto.".to_string())?;
    let blur_dir = clean_windows_path(
        &tools
            .blur_dir()
            .ok_or_else(|| "No se pudo determinar la carpeta de blur.exe.".to_string())?,
    );

    let abs_in = clean_windows_path(
        &input_path
            .canonicalize()
            .unwrap_or_else(|_| input_path.to_path_buf()),
    );
    let abs_out = clean_windows_path(&if output_path.is_absolute() {
        output_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(output_path))
            .unwrap_or_else(|_| output_path.to_path_buf())
    });

    if let Some(parent) = abs_out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Eliminar salida previa para evitar que blur.exe salga con "already exists".
    if abs_out.exists() {
        let _ = std::fs::remove_file(&abs_out);
    }

    let in_dir = abs_in
        .parent()
        .ok_or_else(|| "No se pudo determinar el directorio del video temporal.".to_string())?;
    let local_cfg_path = in_dir.join(".blur-config.cfg");
    let cfg_content = build_blur_cfg_content(blur_cfg, container, export_fps, export_crf)?;
    std::fs::write(&local_cfg_path, cfg_content)
        .map_err(|e| format!("No se pudo escribir .blur-config.cfg temporal: {e}"))?;

    if let Ok(mut st) = progress.lock() {
        st.stage = "Etapa 2/2: Aplicando Motion Blur (blur.exe)...".to_string();
        st.fraction = 0.55;
        st.push_log(format!(
            "Ejecutando Blur en {} (config local: {})",
            blur_dir.display(),
            local_cfg_path.display()
        ));
    }

    let mut child = silent_command(blur_exe)
        .current_dir(&blur_dir)
        .args([
            "-i",
            &abs_in.to_string_lossy(),
            "-o",
            &abs_out.to_string_lossy(),
            "-n",
            "-p",
            "-v",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_file(&local_cfg_path);
            format!("No se pudo iniciar blur.exe: {e}")
        })?;

    let pid = child.id();

    let stdout_handle = child.stdout.take().map(|out| {
        let prog = Arc::clone(progress);
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if let Ok(mut st) = prog.lock() {
                        st.push_log(format!("[blur] {trimmed}"));
                        if let Some(pct) = extract_percent(trimmed) {
                            st.fraction = 0.55 + (pct / 100.0) * 0.43;
                        }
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
                        st.push_log(format!("[blur] {trimmed}"));
                        if let Some(pct) = extract_percent(trimmed) {
                            st.fraction = 0.55 + (pct / 100.0) * 0.43;
                        }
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
            let _ = std::fs::remove_file(&local_cfg_path);
            return Err("Exportación cancelada por el usuario.".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(120)),
            Err(e) => {
                let _ = std::fs::remove_file(&local_cfg_path);
                return Err(format!("Error esperando a blur.exe: {e}"));
            }
        }
    };

    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }
    let _ = std::fs::remove_file(&local_cfg_path);

    if !status.success() {
        return Err(format!(
            "blur.exe finalizó con código de error {status}. Revisa los logs para más detalles."
        ));
    }

    if !abs_out.is_file() {
        return Err(format!(
            "blur.exe terminó pero no se encontró el archivo de salida: {}",
            abs_out.display()
        ));
    }

    Ok(())
}

/// Extrae un porcentaje aproximado `0..=100` de una línea de salida de consola de `blur.exe`.
fn extract_percent(line: &str) -> Option<f32> {
    let idx = line.find('%')?;
    let before = line[..idx].trim_end();
    let num_str: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let val: f32 = num_str.parse().ok()?;
    if (0.0..=100.0).contains(&val) {
        Some(val)
    } else {
        None
    }
}
