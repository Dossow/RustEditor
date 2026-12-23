//! Importación/exportación de subtítulos SRT y generación de formato ASS estilizado para FFmpeg.

use super::project::{SubtitleItem, SubtitlePosition, SubtitleStyle};

/// Convierte una marca de tiempo SRT (`HH:MM:SS,mmm` o `HH:MM:SS.mmm`) a segundos.
fn parse_srt_timestamp(raw: &str) -> Option<f64> {
    let clean = raw.trim().replace(',', ".");
    let mut parts = clean.split(':');
    let h: f64 = parts.next()?.trim().parse().ok()?;
    let m: f64 = parts.next()?.trim().parse().ok()?;
    let s: f64 = parts.next()?.trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Formatea segundos como marca de tiempo SRT (`HH:MM:SS,mmm`).
fn format_srt_timestamp(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let total_ms = (s * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_sec = total_ms / 1000;
    let sec = total_sec % 60;
    let total_min = total_sec / 60;
    let min = total_min % 60;
    let hr = total_min / 60;
    format!("{hr:02}:{min:02}:{sec:02},{ms:03}")
}

/// Formatea segundos como marca de tiempo ASS (`H:MM:SS.cc`).
fn format_ass_timestamp(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let total_cs = (s * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_sec = total_cs / 100;
    let sec = total_sec % 60;
    let total_min = total_sec / 60;
    let min = total_min % 60;
    let hr = total_min / 60;
    format!("{hr}:{min:02}:{sec:02}.{cs:02}")
}

/// Convierte un color RGB `[r, g, b]` al formato ASS `&H00BBGGRR`.
fn rgb_to_ass_color(rgb: [u8; 3]) -> String {
    format!("&H00{:02X}{:02X}{:02X}", rgb[2], rgb[1], rgb[0])
}

/// Parsea el contenido de un archivo `.srt` y devuelve una lista de `SubtitleItem`.
/// Los IDs devueltos son temporales; el proyecto debe reasignarlos con `add_subtitle`.
pub fn parse_srt(content: &str) -> Vec<SubtitleItem> {
    let normalized = content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut result = Vec::new();
    let mut next_id = 1u64;

    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }

        let Some(arrow_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let timing_line = lines[arrow_idx];
        let mut halves = timing_line.split("-->");
        let (Some(start_raw), Some(end_raw)) = (halves.next(), halves.next()) else {
            continue;
        };
        let (Some(start), Some(end)) =
            (parse_srt_timestamp(start_raw), parse_srt_timestamp(end_raw))
        else {
            continue;
        };
        let text = lines[arrow_idx + 1..].join("\n").trim().to_string();
        if text.is_empty() || end <= start {
            continue;
        }
        result.push(SubtitleItem {
            id: next_id,
            start,
            end,
            text,
        });
        next_id += 1;
    }

    result
}

/// Exporta subtítulos a formato `.srt`, aplicando opcionalmente un desplazamiento y recorte.
pub fn export_srt(subtitles: &[SubtitleItem], time_offset: f64, max_dur: Option<f64>) -> String {
    let mut out = String::new();
    let mut index = 1usize;
    let mut sorted: Vec<&SubtitleItem> = subtitles.iter().collect();
    sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));

    for sub in sorted {
        let mut s = sub.start - time_offset;
        let mut e = sub.end - time_offset;
        if e <= 0.0 {
            continue;
        }
        if let Some(limit) = max_dur {
            if s >= limit {
                continue;
            }
            e = e.min(limit);
        }
        s = s.max(0.0);
        if e - s < 0.02 {
            continue;
        }
        out.push_str(&format!(
            "{index}\n{} --> {}\n{}\n\n",
            format_srt_timestamp(s),
            format_srt_timestamp(e),
            sub.text.trim()
        ));
        index += 1;
    }
    out
}

/// Genera el contenido de un archivo `.ass` para quemar subtítulos estilizados con FFmpeg (`libass`).
pub fn generate_ass(
    subtitles: &[SubtitleItem],
    style: &SubtitleStyle,
    width: u32,
    height: u32,
    time_offset: f64,
    max_dur: f64,
) -> String {
    let primary = rgb_to_ass_color(style.text_color);
    let outline = rgb_to_ass_color(style.outline_color);
    let alignment = match style.position {
        SubtitlePosition::Bottom => 2,
        SubtitlePosition::Center => 5,
        SubtitlePosition::Top => 8,
    };
    let margin_v = match style.position {
        SubtitlePosition::Center => 0,
        _ => ((height as f32) * 0.06).round() as u32,
    };
    let font_size = style.font_size.max(10);
    let outline_w = style.outline_width.clamp(0.0, 10.0);

    let mut ass = format!(
        "[Script Info]\n\
ScriptType: v4.00+\n\
PlayResX: {width}\n\
PlayResY: {height}\n\
ScaledBorderAndShadow: yes\n\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,Arial,{font_size},{primary},&H000000FF,{outline},&H80000000,-1,0,0,0,100,100,0,0,1,{outline_w:.1},1,{alignment},24,24,{margin_v},1\n\n\
[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );

    let mut sorted: Vec<&SubtitleItem> = subtitles.iter().collect();
    sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));

    for sub in sorted {
        let mut s = sub.start - time_offset;
        let mut e = sub.end - time_offset;
        if e <= 0.0 || s >= max_dur {
            continue;
        }
        s = s.max(0.0);
        e = e.min(max_dur);
        if e - s < 0.02 {
            continue;
        }
        let escaped_text = sub
            .text
            .trim()
            .replace("\r\n", "\\N")
            .replace('\n', "\\N")
            .replace('\r', "");
        if escaped_text.is_empty() {
            continue;
        }
        ass.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            format_ass_timestamp(s),
            format_ass_timestamp(e),
            escaped_text
        ));
    }

    ass
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_y_exporta_srt_multilinea() {
        let raw = "1\r\n00:00:01,500 --> 00:00:04,250\r\nPrimera línea\r\nSegunda línea\r\n\r\n2\r\n00:00:05.000 --> 00:00:07.000\r\nOtro texto\r\n";
        let items = parse_srt(raw);
        assert_eq!(items.len(), 2);
        assert!((items[0].start - 1.5).abs() < 0.01);
        assert!((items[0].end - 4.25).abs() < 0.01);
        assert_eq!(items[0].text, "Primera línea\nSegunda línea");

        let out = export_srt(&items, 1.0, Some(5.0));
        assert!(out.contains("00:00:00,500 --> 00:00:03,250"));
        assert!(out.contains("00:00:04,000 --> 00:00:05,000"));
    }

    #[test]
    fn genera_ass_con_estilo_y_offset() {
        let items = vec![SubtitleItem {
            id: 1,
            start: 2.0,
            end: 5.0,
            text: "Hola\nMundo".into(),
        }];
        let style = SubtitleStyle {
            font_size: 48,
            text_color: [255, 220, 0],
            outline_color: [0, 0, 0],
            outline_width: 3.0,
            position: SubtitlePosition::Top,
        };
        let ass = generate_ass(&items, &style, 1920, 1080, 1.0, 3.0);
        assert!(ass.contains("PlayResX: 1920"));
        assert!(ass.contains("&H0000DCFF")); // BGR de (255, 220, 0)
        assert!(ass.contains(",8,24,24,")); // Alineación superior
        assert!(ass.contains("Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Hola\\NMundo"));
    }
}
