# RustMux

[English](#english) | [Español](#español)

---

## English

**RustMux** is a lightweight multitrack desktop video editor written in **Rust** with a native HTML/Tailwind UI powered by **WebView2** (`tao` + `wry`), combining **Avidemux-style** fast trimming with multitrack composition, real-time image effects, optional video upscaling, YouTube music download, and optional **Blur (`blur.exe`)** motion blur integration.

### Key Features

- **Language switcher (`EN` / `ES`)**: English is enabled by default, with full Spanish translation available from the top **Language** menu (persisted automatically).
- **Media & Drag & Drop**: Import video, audio, and images via native file dialogs or by dragging files directly into the window.
- **Load music from YouTube**: Download audio tracks using `yt-dlp.exe`, convert them with `ffmpeg.exe` (`MP3`, `WAV`, `M4A`, `OGG/Opus`), and optionally drop them onto the active audio track.
- **Multitrack Timeline**: Add/remove video, audio, and photo overlay tracks; drag clips to move (with magnetic snapping to playhead, A/B markers, and clip edges); trim left/right edges; split clips with the **Razor** tool (`C`); mute individual clips, tracks, or global audio (`M`).
- **Avidemux-style Fast Trimming**: Mark `[ A` and `B ]` points, **Keep A-B**, **Delete A-B**, split at playhead (`S`), and export lossless **Stream Copy** trims in seconds when compatible.
- **Effects & Composition (all optional)**:
  - **Per-layer composition (video & photo)**: quick layout presets (`Full`, `PiP Top-R`, `PiP Bot-R`, `Left Half`, `Right Half`, `Center`), scale, opacity, X/Y position (draggable directly over the preview), flip H/V, rotation (`0°/90°/180°/270°`), **blend modes** (`Normal`, `Multiply`, `Screen`, `Overlay`, `Addition`, `Lighten`, `Darken`, `Difference`, `Soft Light`), and **Chroma Key** (green/blue screen or custom color via FFmpeg `colorkey`).
  - **Color & creative filters**: one-click presets (`None`, `B&W`, `Sepia`, `Cinematic`, `Cool`, `Warm`, `Negative`, `Edges`), brightness, contrast, saturation, hue, temperature, and gamma with live preview and FFmpeg rendering.
  - **Visuals, orientation & fades**: Gaussian blur (`gblur`), vignette (`vignette`), global flip/rotation, and `Fade In` / `Fade Out`.
- **Subtitles**: Add, edit, import, and export `.SRT` files; preview live and export as burned-in stylized **ASS** or soft **SRT** tracks.
- **Export, Upscaling & Quality Control**:
  - Choose full project or `A → B` range, container (`MP4`, `MKV`, `MOV`, `WebM`), codec (`H.264`/`H.265` CPU or NVENC, `VP9`), **FPS** (`Original`, `24`, `30`, `60`, `120`, `144`, or custom), and **CRF** quality.
  - Optional output resolution scaling (`480p`, `720p`, `1080p`, `2K`, `4K`, `2×`, `Vertical 9:16`, or custom `W×H`) with selectable interpolation (`Lanczos`, `Spline`, `Bicubic`, `Bilinear`) and optional enhancement filters (`CAS` adaptive sharpening, `hqdn3d` denoise, `deband`, contrast/saturation).
  - Optional **Blur v1.9** (`blur.exe`) motion blur and frame interpolation pass on export.
- **Automatic Proxy Preview**: Non-native formats in WebView2 (such as `.avi` or `.mkv`) automatically generate a temporary MP4 preview proxy via FFmpeg.
- **Projects**: Save and reload projects as `.ovproj` / `.rmux` JSON files (retrocompatible).

### Download (Ready to Use)

A portable Windows package (`release-stable.rar`) containing `rustmux.exe`, `WebView2Loader.dll`, and the optional external tools (`blur/`, `tools/yt-dlp.exe`) can be distributed via the repository's **Releases** page. It is intentionally excluded from Git via `.gitignore`.

### Architecture

- `src/main.rs`: Native desktop window (`tao` + `wry` WebView2) and drag-and-drop bridge.
- `src/server.rs`: Local `tiny_http` server (`127.0.0.1:0`) with HTTP `Range` (`206 Partial Content`) media streaming and REST API.
- `src/model/`: Project state, multitrack timeline, image effects, composition, subtitles (`SRT`/`ASS`), and export/Blur configs.
- `src/export/`: FFmpeg `filter_complex` builder, `stream_copy` detection, export runner with live progress, and optional `blur.exe` v1.9 integration.
- `src/media/probe.rs`: Media inspection using `ffmpeg -i` (no `ffprobe` required) and `image`.
- `src/youtube.rs`: YouTube audio download pipeline (`yt-dlp.exe` + `ffmpeg.exe`).
- `src/web/index.html`: Single-file bilingual (`EN`/`ES`) UI embedded in the binary.
- `build.rs`: Automatically copies `WebView2Loader.dll` beside the compiled executable on Windows GNU toolchains.

### Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / Pause |
| `←` / `→` | Step previous / next frame |
| `A` / `B` | Set marker A / B at playhead |
| `V` / `C` | Select / Razor tool |
| `S` | Split selected clip at playhead |
| `Delete` | Delete selected item |
| `M` | Toggle global mute |

### Build from Source (Windows)

Requirements:
- Rust (`stable-x86_64-pc-windows-gnu` or MSVC)
- Microsoft Edge WebView2 Runtime (preinstalled on Windows 10/11)
- External `ffmpeg.exe` on `PATH` or inside `./blur/lib/ffmpeg/ffmpeg.exe` (required for media probing, proxy preview, and export)
- Optional: `./blur/blur.exe` (for motion blur) and `./tools/yt-dlp.exe` (for YouTube music downloads)

```powershell
# Run unit tests
cargo test

# Run real E2E tests (requires ffmpeg.exe; Blur test also requires blur.exe)
cargo test e2e_exportacion_recorte_multipista_y_blur -- --ignored --nocapture
cargo test e2e_escalado_y_mejora_calidad -- --ignored --nocapture
cargo test e2e_efectos_imagen_y_composicion -- --ignored --nocapture

# Build release executable
cargo build --release
.\target\release\rustmux.exe
```

> Keep `WebView2Loader.dll` in the same folder as `rustmux.exe` (`build.rs` copies it automatically).

### Credits & Third-Party Tools

**RustMux** is written from scratch in Rust and is **not a fork** of any of the projects below. It only integrates them as **optional external CLI tools** (none of their source code or binaries are committed to this Git repository):

- **[blur](https://github.com/f0e/blur)** by `f0e` (`blur.exe`) — optional motion blur and frame interpolation (**GPL-3.0**)
- **[FFmpeg](https://ffmpeg.org)** (`ffmpeg.exe`, [source](https://git.ffmpeg.org/ffmpeg.git)) — media probing, proxy preview, filtering, and export (**GPL-3.0** for full builds with `libx264`/`libx265`, or **LGPL-2.1+**)
- **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** (`yt-dlp.exe`) — optional audio download for *Load music from YouTube* (**Unlicense**)
- **[Microsoft Edge WebView2 SDK](https://learn.microsoft.com/en-us/microsoft-edge/webview2/)** (`WebView2Loader.dll`) — native HTML rendering host

See **[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)** for full attributions, Rust crate licenses, and GPL-3.0 notices for the portable release archive (`release-stable.rar`).

### License

The source code of **RustMux** is licensed under the **[MIT License](LICENSE)**. Third-party tools remain governed by their own licenses listed above.

---

## Español

**RustMux** es un editor de video multipista ligero para escritorio escrito en **Rust**, con interfaz gráfica nativa HTML/Tailwind en **WebView2** (`tao` + `wry`), que combina recorte rápido estilo **Avidemux** con composición multipista, efectos de imagen en tiempo real, escalado opcional de resolución, descarga de música desde YouTube e integración opcional con **Blur (`blur.exe`)**.

### Características principales

- **Selector de idioma (`Language`: English / Español)**: inglés activo por defecto, con traducción completa al español accesible desde el menú superior **Language / Idioma** (la preferencia se guarda automáticamente).
- **Medios y Arrastrar y Soltar**: importa videos, audios e imágenes mediante diálogos nativos o arrastrando archivos directamente a la ventana.
- **Load music from YouTube**: descarga audio con `yt-dlp.exe`, lo convierte con `ffmpeg.exe` (`MP3`, `WAV`, `M4A`, `OGG/Opus`) y opcionalmente lo añade a la pista de audio activa.
- **Línea de tiempo multipista**: añade/elimina pistas de video, audio y fotos; mueve clips arrastrando el cuerpo (con ajuste magnético al cabezal, marcadores A/B y bordes); recorta arrastrando los extremos; divide con la herramienta **Recortar / Navaja** (`C`); silencia clips, pistas o el audio global (`M`).
- **Recorte rápido estilo Avidemux**: marcadores `[ A` y `B ]`, **Conservar A-B**, **Eliminar A-B**, dividir en cabezal (`S`) y exportación instantánea sin recodificar (**Stream Copy**) cuando es compatible.
- **Efectos de imagen y composición (todos opcionales)**:
  - **Composición por capa (video y foto)**: presets rápidos (`Completa`, `PiP Arr-Der`, `PiP Abj-Der`, `Mitad Izq`, `Mitad Der`, `Centrar`), escala, opacidad, posición X/Y (arrastrable en el visor), espejo H/V, rotación (`0°/90°/180°/270°`), **modos de fusión** (`Normal`, `Multiply`, `Screen`, `Overlay`, `Addition`, `Lighten`, `Darken`, `Difference`, `Soft Light`) y **Chroma Key** (pantalla verde/azul o color personalizado vía FFmpeg `colorkey`).
  - **Color y filtros creativos**: presets de 1 clic (`Ninguno`, `B/N`, `Sepia`, `Cine`, `Frío`, `Cálido`, `Negativo`, `Bordes`), brillo, contraste, saturación, matiz (hue), temperatura y gamma con vista previa en vivo y renderizado real en FFmpeg.
  - **Visuales, orientación y fundidos**: desenfoque gaussiano (`gblur`), viñeta (`vignette`), espejo/rotación global y fundidos de entrada/salida (`Fade In` / `Fade Out`).
- **Subtítulos**: crea, edita, importa y exporta `.SRT`; previsualización en vivo y exportación quemada (**ASS**) o como pista blanda (**SRT**).
- **Exportación, escalado y calidad**:
  - Rango completo o `A → B`, contenedor (`MP4`, `MKV`, `MOV`, `WebM`), códec (`H.264`/`H.265` CPU o NVENC, `VP9`), **FPS** (`Original`, `24`, `30`, `60`, `120`, `144` o personalizado) y calidad **CRF**.
  - Escalado opcional (`480p`, `720p`, `1080p`, `2K`, `4K`, `2×`, `Vertical 9:16` o personalizado `Ancho×Alto`) con algoritmo elegible (`Lanczos`, `Spline`, `Bicubic`, `Bilinear`) y filtros de mejora (`CAS`, `hqdn3d`, `deband`, contraste/saturación).
  - Etapa opcional de motion blur e interpolación con **Blur v1.9** (`blur.exe`).
- **Proxy automático**: los formatos no nativos de WebView2 (como `.avi` o `.mkv`) generan automáticamente un proxy MP4 temporal con FFmpeg.
- **Proyectos**: guarda y abre proyectos `.ovproj` / `.rmux` en JSON (retrocompatibles).

### Descarga lista para usar

El paquete portable para Windows (`release-stable.rar`), con `rustmux.exe`, `WebView2Loader.dll` y las herramientas externas opcionales (`blur/`, `tools/yt-dlp.exe`), se distribuye aparte en la sección **Releases** de GitHub y está excluido del repositorio mediante `.gitignore`.

### Atajos de teclado

| Tecla | Acción |
| --- | --- |
| `Espacio` | Reproducir / Pausar |
| `←` / `→` | Fotograma anterior / siguiente |
| `A` / `B` | Marcar punto A / B en el cabezal |
| `V` / `C` | Herramienta Selección / Navaja |
| `S` | Dividir clip seleccionado en el cabezal |
| `Supr` | Eliminar elemento seleccionado |
| `M` | Silenciar / activar audio global |

### Compilación desde el código fuente (Windows)

Requisitos:
- Rust (`stable-x86_64-pc-windows-gnu` o MSVC)
- WebView2 Runtime (preinstalado en Windows 10/11)
- `ffmpeg.exe` en el `PATH` o en `./blur/lib/ffmpeg/ffmpeg.exe`
- Opcionales: `./blur/blur.exe` y `./tools/yt-dlp.exe`

```powershell
# Pruebas unitarias
cargo test

# Pruebas E2E reales (requieren ffmpeg.exe; la de Blur requiere blur.exe)
cargo test e2e_exportacion_recorte_multipista_y_blur -- --ignored --nocapture
cargo test e2e_escalado_y_mejora_calidad -- --ignored --nocapture
cargo test e2e_efectos_imagen_y_composicion -- --ignored --nocapture

# Compilar ejecutable release
cargo build --release
.\target\release\rustmux.exe
```

> Mantén `WebView2Loader.dll` junto a `rustmux.exe` (`build.rs` la copia automáticamente).

### Créditos y Herramientas de Terceros

**RustMux** está escrito desde cero en Rust y **no es un *fork*** de ninguno de los proyectos listados a continuación. Únicamente los integra como **herramientas externas opcionales por línea de comandos (CLI)** (ningún código fuente ni binario de terceros se sube a este repositorio Git):

- **[blur](https://github.com/f0e/blur)** de `f0e` (`blur.exe`) — *motion blur* e interpolación de cuadros opcional (**GPL-3.0**)
- **[FFmpeg](https://ffmpeg.org)** (`ffmpeg.exe`, [código fuente](https://git.ffmpeg.org/ffmpeg.git)) — inspección multimedia, proxy de vista previa, filtros y exportación (**GPL-3.0** en compilaciones completas con `libx264`/`libx265`, o **LGPL-2.1+**)
- **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** (`yt-dlp.exe`) — descarga opcional de audio para *Load music from YouTube* (**Unlicense**)
- **[Microsoft Edge WebView2 SDK](https://learn.microsoft.com/en-us/microsoft-edge/webview2/)** (`WebView2Loader.dll`) — entorno nativo para la interfaz HTML

Consulta **[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)** para el detalle completo de atribuciones, licencias de *crates* de Rust y avisos GPL-3.0 aplicables al paquete portable (`release-stable.rar`).

### Licencia

El código fuente de **RustMux** está publicado bajo la **[Licencia MIT](LICENSE)**. Las herramientas de terceros se rigen por sus propias licencias indicadas arriba.
