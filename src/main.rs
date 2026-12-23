//! Punto de entrada de RustMux: ventana nativa WebView2 (`tao` + `wry`)
//! conectada al servidor HTTP local y al motor multimedia en Rust (FFmpeg + Blur opcional).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod export;
mod media;
mod model;
mod server;
mod tools;
mod youtube;

use std::sync::{Arc, Mutex};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{DragDropEvent, WebViewBuilder};

use server::{import_paths_into_state, start_server, SharedState};
use tools::ExternalTools;

/// Eventos personalizados enviados desde hilos secundarios al bucle principal de la ventana.
enum UserEvent {
    RefreshFrontend,
}

fn main() -> wry::Result<()> {
    let tools = ExternalTools::discover();
    let shared_state = Arc::new(Mutex::new(SharedState::new(tools)));
    let server = start_server(Arc::clone(&shared_state))
        .expect("No se pudo iniciar el servidor local de RustMux");

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("RustMux - Video Editor")
        .with_inner_size(LogicalSize::new(1380.0, 860.0))
        .with_min_inner_size(LogicalSize::new(1024.0, 680.0))
        .build(&event_loop)
        .expect("No se pudo crear la ventana principal");

    let dnd_state = Arc::clone(&shared_state);
    let dnd_proxy = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_url(&server.url)
        .with_background_color((9, 12, 17, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let st = Arc::clone(&dnd_state);
                let pr = dnd_proxy.clone();
                std::thread::spawn(move || {
                    let auto_add = st
                        .lock()
                        .map(|g| !g.project.has_any_video_clip())
                        .unwrap_or(false);
                    if import_paths_into_state(&st, &paths, auto_add, Some(0), 0.0).is_ok() {
                        let _ = pr.send_event(UserEvent::RefreshFrontend);
                    }
                });
                return true;
            }
            false
        })
        .build(&window)?;

    let cleanup_state = Arc::clone(&shared_state);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(UserEvent::RefreshFrontend) => {
                let _ = webview.evaluate_script(
                    "window.__rustmuxRefresh && window.__rustmuxRefresh();",
                );
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                server.stop();
                if let Ok(mut g) = cleanup_state.lock() {
                    g.cleanup();
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
