//! Motor de exportación multipista con FFmpeg e integración opcional con `blur.exe`.

pub mod blur_runner;
pub mod ffmpeg_builder;
pub mod runner;

pub use ffmpeg_builder::can_stream_copy;
pub use runner::{ExportJob, ExportProgress};
