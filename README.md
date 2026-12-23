# 🎬 RustMux

[English](#-english) | [Español](#-español)

---

## 🇬🇧 English

**RustMux** is a fast, lightweight multitrack video editor written in **Rust**, featuring a native **HTML/Tailwind GUI powered by WebView2**. It combines **Avidemux**-style quick trimming with modern image enhancement tools, Chroma Key compositing, advanced upscaling, optional **Blur (`blur.exe`)** integration, and direct music downloading from **YouTube**.

### ✨ Key Features

#### 🎵 Direct YouTube Music Download & Integration
* **Load music from YouTube**: downloads audio directly from YouTube links using `yt-dlp.exe`.
* Automatic conversion via `ffmpeg.exe` to `MP3`, `WAV`, `M4A`, or `Opus`, loading the track straight into your active timeline.

#### 🎨 Image Enhancement & Creative Filters
* **Optional visual enhancement on export**: adaptive sharpening (`cas`), noise reduction (`hqdn3d`), debanding (`deband`), and fine contrast/saturation tuning (`eq`).
* **Color & 1-click presets**: `None`, `B&W`, `Sepia`, `Cinema`, `Cold`, `Warm`, `Negative`, and `Edges`.
* **Real-time adjustments**: brightness, contrast, saturation, hue, temperature, and gamma with live preview and native FFmpeg rendering.
* **Visual effects & fades**: cinematic vignette (`vignette`), global mirror/rotation, and `Fade In` / `Fade Out` transitions.

#### 🟩 Chroma Key & Multitrack Compositing
* **Chroma Key**: green screen or custom color removal with similarity and blend/smoothing controls.
* **Per-layer compositing (video & image)**: quick presets (`Full`, `PiP Top-Right`, `PiP Bottom-Right`, `Left Half`, `Right Half`, `Center`), scale, opacity, rotation (`0°/90°/180°/270°`), horizontal/vertical flip, and direct drag-to-position on the viewer.
* **Blend modes**: `Normal`, `Multiply`, `Screen`, `Overlay`, `Addition`, `Lighten`, `Darken`, `Difference`, and `SoftLight`.

#### 💨 Clip Blur (Gaussian & Motion Blur)
* **Gaussian blur (`gblur`)**: apply directly as a visual effect on your clips.
* **Optional `blur.exe` v1.9 integration**: apply local motion blur and interpolation during export with real-time progress and logs.

#### 📐 Advanced Image Scaling
* **Output resolutions**: `Original`, `480p`, `720p`, `1080p`, `2K`, `4K`, `2×`, `Vertical 9:16`, or custom (`Width × Height`).
* **Scaling algorithms**: `Lanczos`, `Spline`, `Bicubic`, and `Bilinear`.

#### ✂️ Multitrack Editing & Quick Trimming (Avidemux Style)
* **Versatile import**: `+ Video`, `+ Audio`, `+ Photo` buttons (native Windows dialogs) or direct *drag & drop* into the window.
* **Multitrack timeline**: manage multiple video, audio, and alpha-transparent PNG image tracks; drag to move or trim edges; split precisely with the `Razor / Cut` tool; mute individual tracks, clips, or global audio.
* **Lossless A-B trimming (`stream_copy`)**: `[ A` and `B ]` markers, `Keep A-B`, `Delete A-B`, `Split (S)`, and `Save Trim (A-B)`.
* **Subtitles**: built-in editor with `.srt` import/export, customizable size, color, and position (burned-in ASS or SRT track).
* **Flexible export**: FPS selection (`Original`, `24`, `30`, `60`, `120`, `144`, or custom), containers (`MP4`, `MKV`, `MOV`, `WebM`), codecs (`H.264/H.265` CPU or `NVENC`, `VP9`), and `CRF` quality control.
* **Project management**: save and load sessions in `.ovproj` / `.rmux` format.

### 🏗️ Architecture

* **Native window (`tao` + `wry`)**: renders the HTML interface (`src/web/index.html`) inside WebView2 with native drag-and-drop file support.
* **Local HTTP server (`tiny_http` on `127.0.0.1:0`)**:
  * Serves the RustMux UI and local REST API (`/api/*`).
  * Streams local media using HTTP `Range` (`206 Partial Content`) for smooth, hardware-accelerated playback in `<video>`, `<audio>`, and `<img>`.
  * Automatically generates a temporary MP4 proxy via `ffmpeg.exe` if WebView2 does not natively support the input format (e.g., `.avi`, `.mkv`, `.flv`).
* **Rust engine (`FFmpeg` + optional `Blur`)**:
  * Lightweight media inspection using `ffmpeg -i` (`src/media/probe.rs`), without requiring `ffprobe`.
  * Isolated integration with `blur/blur.exe` v1.9 (`src/export/blur_runner.rs`).
* **Build script (`build.rs`)**: automatically copies `WebView2Loader.dll` next to the executable when building for `x86_64-pc-windows-gnu`.

### ⌨️ Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / Pause |
| `←` / `→` | Step backward / forward one frame |
| `A` / `B` | Set A / B marker at playhead |
| `V` / `C` | Selection / Razor tool |
| `S` | Split selected clip at playhead |
| `Del` | Delete selected item |
| `M` | Mute / unmute global audio |

### 🚀 Build & Run

#### Requirements (Windows)
* Rust toolchain: `x86_64-pc-windows-gnu`
* External binaries in the project/PATH depending on features used: `ffmpeg.exe`, `yt-dlp.exe`, and (optional) `blur/blur.exe`.

#### Build and run in Release mode

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\mingw-tools;$env:PATH"
cargo build --release
.\target\release\openvideo.exe
```

> **Note:** Make sure to keep `WebView2Loader.dll` in the same folder as `openvideo.exe` (`build.rs` copies it automatically during compilation).

### 🧪 Testing

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\mingw-tools;$env:PATH"

# Unit tests (includes Range parsing and tiny_http 206 Partial Content server)
cargo test

# Real E2E test with ffmpeg.exe and blur.exe
cargo test e2e_exportacion_recorte_multipista_y_blur -- --ignored --nocapture

# Real E2E test for image effects and compositing
cargo test e2e_efectos_imagen_y_composicion -- --ignored --nocapture
```

### 🔧 Technical Note on `blur.exe` v1.9

The bundled `blur/blur.exe` binary has a bug when receiving both `-c` and `-o` flags simultaneously. RustMux works around this by writing a `.blur-config.cfg` file inside an isolated temporary folder next to the intermediate video and running:

```text
blur.exe -i <in> -o <out> -n -p -v
```

This allows the process to run inside `blur/` without altering your original files or overwriting your `blur/.blur-config.cfg`.

---

## 🇪🇸 Español

**RustMux** es un editor de video multipista rápido y ligero escrito en **Rust**, con una interfaz gráfica nativa basada en **HTML/Tailwind sobre WebView2**. Combina la agilidad de recorte rápido estilo **Avidemux** con herramientas modernas de mejora de imagen, composición con Chroma Key, escalado avanzado, integración con **Blur (`blur.exe`)** y descarga directa de música desde **YouTube**.

### ✨ Características Principales

#### 🎵 Descarga e Integración Directa de Música desde YouTube
* **Load music from YouTube**: descarga audio directamente desde enlaces de YouTube utilizando `yt-dlp.exe`.
* Conversión automática con `ffmpeg.exe` a `MP3`, `WAV`, `M4A` u `Opus`, integrando la pista descargada directamente en tu línea de tiempo activa.

#### 🎨 Mejora de Imagen y Filtros Creativos
* **Mejora visual opcional al exportar**: nitidez adaptativa (`cas`), reducción de ruido (`hqdn3d`), eliminación de banding (`deband`) y ajuste fino de contraste/saturación (`eq`).
* **Color y presets de 1 clic**: `Ninguno`, `B/N`, `Sepia`, `Cine`, `Frío`, `Cálido`, `Negativo` y `Bordes`.
* **Ajustes en tiempo real**: brillo, contraste, saturación, matiz (*hue*), temperatura y gamma con vista previa instantánea y renderizado nativo en FFmpeg.
* **Efectos visuales y fundidos**: viñeta cinematográfica (`vignette`), espejo/rotación global y transiciones de `Fade In` / `Fade Out`.

#### 🟩 Integración con Chroma Key y Composición Multipista
* **Chroma Key**: eliminación de pantalla verde o color configurable con controles de similitud y suavizado.
* **Composición por capa (video y foto)**: presets rápidos (`Completa`, `PiP Arr-Der`, `PiP Abj-Der`, `Mitad Izq`, `Mitad Der`, `Centrar`), escala, opacidad, rotación (`0°/90°/180°/270°`), espejo horizontal/vertical y posicionamiento arrastrando directamente sobre el visor.
* **Modos de fusión**: `Normal`, `Multiply`, `Screen`, `Overlay`, `Addition`, `Lighten`, `Darken`, `Difference` y `SoftLight`.

#### 💨 Blur de Clips (Desenfoque e Interpolación)
* **Desenfoque gaussiano (`gblur`)**: aplicable directamente como efecto visual en tus clips.
* **Integración opcional con `blur.exe` v1.9**: aplica *motion blur* e interpolación local durante la exportación con barra de progreso y logs en tiempo real.

#### 📐 Escalado de Imagen Avanzado
* **Resoluciones de salida**: `Original`, `480p`, `720p`, `1080p`, `2K`, `4K`, `2×`, `Vertical 9:16` o personalizada (`Ancho × Alto`).
* **Algoritmos de escalado**: `Lanczos`, `Spline`, `Bicubic` y `Bilinear`.

#### ✂️ Edición Multipista y Recorte Rápido (Estilo Avidemux)
* **Importación versátil**: botones `+ Video`, `+ Audio`, `+ Foto` (diálogos nativos de Windows) o *drag & drop* directo en la ventana.
* **Línea de tiempo multipista**: gestiona múltiples pistas de video, audio y fotos PNG con transparencia alfa; arrastra para mover o recortar bordes; divide con precisión usando la herramienta `Navaja / Recortar`; silencia pistas, clips o el audio global.
* **Recorte A-B sin recodificar (`stream_copy`)**: marcadores `[ A` y `B ]`, `Conservar A-B`, `Eliminar A-B`, `Dividir (S)` y `Guardar Recorte (A-B)`.
* **Subtítulos**: edición integrada con importación/exportación `.srt`, personalización de tamaño, color y posición (quemados en formato ASS o como pista SRT).
* **Exportación flexible**: selección de FPS (`Original`, `24`, `30`, `60`, `120`, `144` o personalizado), contenedores (`MP4`, `MKV`, `MOV`, `WebM`), códecs (`H.264/H.265` CPU o `NVENC`, `VP9`) y control de calidad `CRF`.
* **Gestión de proyectos**: guarda y abre tus sesiones en formato `.ovproj` / `.rmux`.

### 🏗️ Arquitectura

* **Ventana nativa (`tao` + `wry`)**: renderiza la interfaz HTML (`src/web/index.html`) en WebView2 con soporte nativo para arrastrar y soltar archivos.
* **Servidor HTTP local (`tiny_http` en `127.0.0.1:0`)**:
  * Sirve la interfaz de RustMux y la API REST local (`/api/*`).
  * Transmite medios locales mediante HTTP `Range` (`206 Partial Content`) para reproducción fluida acelerada por hardware en `<video>`, `<audio>` e `<img>`.
  * Genera automáticamente un proxy MP4 temporal con `ffmpeg.exe` si WebView2 no soporta nativamente el formato de entrada (ej. `.avi`, `.mkv`, `.flv`).
* **Motor en Rust (`FFmpeg` + `Blur` opcional)**:
  * Inspección multimedia ligera usando `ffmpeg -i` (`src/media/probe.rs`), sin requerir `ffprobe`.
  * Integración aislada con `blur/blur.exe` v1.9 (`src/export/blur_runner.rs`).
* **Script de compilación (`build.rs`)**: copia automáticamente `WebView2Loader.dll` junto al ejecutable al compilar en `x86_64-pc-windows-gnu`.

### ⌨️ Atajos de Teclado

| Tecla | Acción |
| --- | --- |
| `Espacio` | Reproducir / Pausar |
| `←` / `→` | Retroceder / avanzar un cuadro |
| `A` / `B` | Fijar marcador A / B en el cabezal |
| `V` / `C` | Herramienta Selección / Navaja |
| `S` | Dividir clip seleccionado en el cabezal |
| `Supr` | Eliminar elemento seleccionado |
| `M` | Silenciar / activar audio global |

### 🚀 Compilación y Ejecución

#### Requisitos (Windows)
* Toolchain de Rust: `x86_64-pc-windows-gnu`
* Binarios externos en el proyecto/PATH según las funciones que uses: `ffmpeg.exe`, `yt-dlp.exe` y (opcional) `blur/blur.exe`.

#### Compilar y ejecutar en modo Release

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\mingw-tools;$env:PATH"
cargo build --release
.\target\release\openvideo.exe
```

> **Nota:** Asegúrate de mantener `WebView2Loader.dll` en la misma carpeta que `openvideo.exe` (el script `build.rs` la copia automáticamente al compilar).

### 🧪 Pruebas

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\mingw-tools;$env:PATH"

# Tests unitarios (incluye parseo Range y servidor tiny_http 206 Partial Content)
cargo test

# Prueba E2E real con ffmpeg.exe y blur.exe
cargo test e2e_exportacion_recorte_multipista_y_blur -- --ignored --nocapture

# Prueba E2E real de efectos de imagen y composición
cargo test e2e_efectos_imagen_y_composicion -- --ignored --nocapture
```

### 🔧 Nota Técnica sobre `blur.exe` v1.9

El binario `blur/blur.exe` incluido presenta un error al recibir simultáneamente los parámetros `-c` y `-o`. RustMux resuelve esto escribiendo un archivo `.blur-config.cfg` dentro de una carpeta temporal aislada junto al video intermedio y ejecutando:

```text
blur.exe -i <in> -o <out> -n -p -v
```

De esta forma, el proceso corre dentro de `blur/` sin modificar tus archivos originales ni sobrescribir tu `blur/.blur-config.cfg`.
