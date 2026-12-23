//! Módulo para inspección de archivos multimedia (video, audio e imágenes).

pub mod probe;

pub use probe::{probe_image, probe_media, MediaInfo};
