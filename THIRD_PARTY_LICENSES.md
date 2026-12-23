# Third-Party Licenses & Credits / Licencias de Terceros y Créditos

[English](#english) | [Español](#español)

---

## English

The source code of **RustMux** (everything in `src/`, `build.rs`, `Cargo.toml`, etc.) is original software licensed under the **[MIT License](LICENSE)**.

**RustMux is NOT a fork** of `f0e/blur` or any other project listed below. It does not bundle their source code in this Git repository; it only invokes optional external executables via the command line (CLI) when present on the user's system or distributed alongside the portable release archive.

### External Optional Tools

| Tool | Author / Project | Official Source | License | Role in RustMux |
| --- | --- | --- | --- | --- |
| **blur** (`blur.exe`) | `f0e` / `f0e/blur` | https://github.com/f0e/blur | **GNU General Public License v3.0 (GPL-3.0)** | Optional motion blur and frame interpolation pass on export |
| **FFmpeg** (`ffmpeg.exe`) | FFmpeg Project (Windows builds e.g. [gyan.dev](https://www.gyan.dev/ffmpeg/builds/)) | https://ffmpeg.org / https://git.ffmpeg.org/ffmpeg.git | **GPL-3.0** (full builds with `libx264`/`libx265`) or **LGPL-2.1+** | Media probing, proxy preview generation, filtering, and export |
| **yt-dlp** (`yt-dlp.exe`) | yt-dlp Contributors | https://github.com/yt-dlp/yt-dlp | **The Unlicense** | Optional audio download for *Load music from YouTube* |

### Runtime & SDK Components

| Component | Source / Vendor | License |
| --- | --- | --- |
| **WebView2 Loader** (`WebView2Loader.dll`) | Microsoft Corporation ([WebView2 SDK](https://learn.microsoft.com/en-us/microsoft-edge/webview2/)) | Microsoft Edge WebView2 SDK License |

### Rust Dependencies (`Cargo.toml`)

All direct Rust crates used to build RustMux are distributed under permissive open-source licenses:

- [`tao`](https://github.com/tauri-apps/tao) — Apache-2.0
- [`wry`](https://github.com/tauri-apps/wry) — Apache-2.0 / MIT
- [`tiny_http`](https://github.com/tiny-http/tiny-http) — MIT / Apache-2.0
- [`rfd`](https://github.com/PolyMeilex/rfd) — MIT
- [`image`](https://github.com/image-rs/image) — MIT / Apache-2.0
- [`serde`](https://github.com/serde-rs/serde) — MIT / Apache-2.0
- [`serde_json`](https://github.com/serde-rs/json) — MIT / Apache-2.0
- [`regex`](https://github.com/rust-lang/regex) — MIT / Apache-2.0

### GPL-3.0 Compliance Notice for Portable Releases (`release-stable.rar`)

When `release-stable.rar` is published on GitHub Releases containing third-party binaries such as **`blur.exe`** (**GPL-3.0**) and **`ffmpeg.exe`** (**GPL-3.0**):

- Those binaries remain **independent, separate programs** governed by their own **GNU General Public License v3.0** (`https://www.gnu.org/licenses/gpl-3.0.html`).
- Their corresponding source code is publicly available at their official upstream repositories linked above (`https://github.com/f0e/blur` and `https://git.ffmpeg.org/ffmpeg.git`).
- The **MIT License** in `LICENSE` applies **exclusively** to the RustMux source code and binary (`rustmux.exe`), and does not relicense any third-party tool.

---

## Español

El código fuente de **RustMux** (`src/`, `build.rs`, `Cargo.toml`, etc.) es software original publicado bajo la **[Licencia MIT](LICENSE)**.

**RustMux NO es un *fork*** de `f0e/blur` ni de ninguno de los proyectos listados abajo. No incluye su código fuente en este repositorio Git; únicamente ejecuta herramientas externas opcionales mediante línea de comandos (CLI) cuando están disponibles en el equipo o incluidas junto al paquete portable de *Releases*.

### Herramientas Externas Opcionales

| Herramienta | Autor / Proyecto | Código fuente oficial | Licencia | Uso en RustMux |
| --- | --- | --- | --- | --- |
| **blur** (`blur.exe`) | `f0e` / `f0e/blur` | https://github.com/f0e/blur | **GNU General Public License v3.0 (GPL-3.0)** | Etapa opcional de *motion blur* e interpolación de cuadros al exportar |
| **FFmpeg** (`ffmpeg.exe`) | FFmpeg Project (builds Windows p. ej. [gyan.dev](https://www.gyan.dev/ffmpeg/builds/)) | https://ffmpeg.org / https://git.ffmpeg.org/ffmpeg.git | **GPL-3.0** (builds con `libx264`/`libx265`) o **LGPL-2.1+** | Inspección de medios, proxy de vista previa, filtros y exportación |
| **yt-dlp** (`yt-dlp.exe`) | yt-dlp Contributors | https://github.com/yt-dlp/yt-dlp | **The Unlicense** | Descarga opcional de audio en *Load music from YouTube* |

### Componentes de Ejecución y SDK

| Componente | Proveedor / Origen | Licencia |
| --- | --- | --- |
| **WebView2 Loader** (`WebView2Loader.dll`) | Microsoft Corporation ([WebView2 SDK](https://learn.microsoft.com/en-us/microsoft-edge/webview2/)) | Microsoft Edge WebView2 SDK License |

### Dependencias de Rust (`Cargo.toml`)

Todos los *crates* directos utilizados para compilar RustMux cuentan con licencias permisivas:

- [`tao`](https://github.com/tauri-apps/tao) — Apache-2.0
- [`wry`](https://github.com/tauri-apps/wry) — Apache-2.0 / MIT
- [`tiny_http`](https://github.com/tiny-http/tiny-http) — MIT / Apache-2.0
- [`rfd`](https://github.com/PolyMeilex/rfd) — MIT
- [`image`](https://github.com/image-rs/image) — MIT / Apache-2.0
- [`serde`](https://github.com/serde-rs/serde) — MIT / Apache-2.0
- [`serde_json`](https://github.com/serde-rs/json) — MIT / Apache-2.0
- [`regex`](https://github.com/rust-lang/regex) — MIT / Apache-2.0

### Aviso de cumplimiento GPL-3.0 para el paquete portable (`release-stable.rar`)

Cuando `release-stable.rar` se distribuye en GitHub Releases incluyendo binarios de terceros como **`blur.exe`** (**GPL-3.0**) y **`ffmpeg.exe`** (**GPL-3.0**):

- Dichos binarios siguen siendo **programas independientes y separados**, regidos por su propia **GNU General Public License v3.0** (`https://www.gnu.org/licenses/gpl-3.0.html`).
- Su código fuente correspondiente está disponible públicamente en sus repositorios oficiales enlazados arriba (`https://github.com/f0e/blur` y `https://git.ffmpeg.org/ffmpeg.git`).
- La **Licencia MIT** de `LICENSE` aplica **exclusivamente** al código fuente y ejecutable de RustMux (`rustmux.exe`), y no relicencia ninguna herramienta de terceros.
