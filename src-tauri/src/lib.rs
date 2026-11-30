mod commands;
mod lifecycle;

use midi_hub_engine::backend::winmm::WinMmBackend;
use midi_hub_engine::backend::MidiBackend;
use midi_hub_engine::core::{ErrorCode, MidiError};
use midi_hub_engine::engine::runtime::{Engine, EngineOptions, PortVerifier};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent, WindowEvent};

pub const LIST_ARGUMENT: &str = "--list-midi";
pub const AUTOSTART_ARGUMENT: &str = "--autostart";

pub struct AppState {
    pub engine: Arc<Engine>,
    /// File chosen in the last import preview; applying re-reads only this.
    pub pending_import: Mutex<Option<PathBuf>>,
}

pub fn print_midi_names() {
    use std::io::Write;
    if let Ok(list) = WinMmBackend::new().enumerate() {
        let mut out = std::io::stdout().lock();
        for endpoint in list {
            let _ = writeln!(out, "{}", endpoint.name);
        }
    }
}

fn port_verifier() -> PortVerifier {
    Box::new(|| {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let fail = |e: std::io::Error| MidiError::new(ErrorCode::EndpointCreateFailed, format!("could not verify the port: {e}"));
        let exe = std::env::current_exe().map_err(fail)?;
        let out = std::process::Command::new(exe).arg(LIST_ARGUMENT).creation_flags(CREATE_NO_WINDOW).output().map_err(fail)?;
        Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
    })
}

fn backends() -> Vec<Box<dyn MidiBackend>> {
    #[allow(unused_mut)]
    let mut list: Vec<Box<dyn MidiBackend>> = vec![Box::new(WinMmBackend::new())];
    #[cfg(feature = "tevirtualmidi")]
    list.push(Box::new(midi_hub_provider_tevirtualmidi::TeVirtualMidi::new()));
    list
}

pub fn run() {
    let app = tauri::Builder::default()
        // Must be first: a second launch only focuses the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| lifecycle::show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(commands::handler())
        .setup(|app| {
            // MIDIHUB_CONFIG_DIR lets tests run against a throwaway folder.
            let config_dir = match std::env::var_os("MIDIHUB_CONFIG_DIR") {
                Some(d) => PathBuf::from(d),
                None => app.path().app_config_dir()?,
            };
            let (changed_tx, changed_rx) = mpsc::sync_channel::<()>(1);
            let engine = Engine::start(EngineOptions {
                config_dir: Some(config_dir),
                backends: backends(),
                power_events: true,
                port_verifier: Some(port_verifier()),
                on_change: Some(Arc::new(move || {
                    let _ = changed_tx.try_send(());
                })),
            })?;
            app.manage(AppState { engine: engine.clone(), pending_import: Mutex::new(None) });
            lifecycle::setup(app.handle(), changed_rx)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                lifecycle::close_requested(window.app_handle());
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|handle, event| {
            if let RunEvent::Exit = event {
                if let Some(state) = handle.try_state::<AppState>() {
                    state.engine.shutdown();
                }
            }
        }),
        Err(e) => {
            eprintln!("MIDI Hub could not start: {e}");
            std::process::exit(1);
        }
    }
}
