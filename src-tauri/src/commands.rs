//! The typed IPC surface. All commands are async so that they never run on the
//! window thread. File paths only ever come from native dialogs opened here.
use crate::{lifecycle, AppState};
use midi_hub_engine::config::{write_atomic, BackendChoice, PortDef, Preset, Restore, Settings};
use midi_hub_engine::core::{EndpointRef, ErrorCode, MidiError, Result};
use midi_hub_engine::engine::monitor::MonitorBatch;
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::runtime::{ImportPreview, Preview, PreviewInput, Snapshot, SourceNotes};
use midi_hub_engine::engine::smf::{SmfSummary, SmfType};
use std::path::PathBuf;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

const MAX_EXPORT_BYTES: usize = 16 * 1024 * 1024;
type App<'a> = State<'a, AppState>;

fn save_dialog(app: &AppHandle, name: &str, kind: &str, extension: &str) -> Option<PathBuf> {
    app.dialog().file().set_file_name(name).add_filter(kind, &[extension]).blocking_save_file()?.into_path().ok()
}
fn open_dialog(app: &AppHandle, kind: &str, extension: &str) -> Option<PathBuf> {
    app.dialog().file().add_filter(kind, &[extension]).blocking_pick_file()?.into_path().ok()
}
/// Keep the characters that are legal in a Windows file name.
fn file_stem(name: &str) -> String {
    let clean: String = name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
    if clean.trim().is_empty() {
        "midi-hub".into()
    } else {
        clean.trim().into()
    }
}

macro_rules! forward {
    ($($name:ident($($arg:ident : $type:ty),*) -> $out:ty = $engine:ident => $body:expr;)*) => {
        $(
            #[tauri::command]
            async fn $name(state: App<'_>, $($arg: $type),*) -> Result<$out> {
                let $engine = &state.engine;
                $body
            }
        )*
    };
}

forward! {
    snapshot() -> Snapshot = e => e.snapshot();
    refresh() -> () = e => e.refresh();
    save_route(route: Route) -> Route = e => e.save_route(route);
    delete_route(id: String) -> () = e => e.delete_route(&id);
    set_route_enabled(id: String, enabled: bool, acknowledge_loop: bool) -> () = e => e.set_route_enabled(&id, enabled, acknowledge_loop);
    set_route_muted(id: String, muted: bool) -> () = e => e.set_route_muted(&id, muted);
    set_paused(paused: bool) -> () = e => e.set_paused(paused);
    set_pc_sound(on: bool) -> usize = e => e.set_pc_sound(on);
    note_activity() -> Vec<SourceNotes> = e => Ok(e.note_activity());
    panic_stop(route: Option<String>) -> () = e => e.panic(route);
    reset_breaker(id: String) -> () = e => e.reset_breaker(&id);
    set_listening(endpoint: String, on: bool) -> () = e => e.set_listening(&endpoint, on);
    send_test(endpoint: String, bytes: Vec<u8>) -> () = e => e.send_test(&endpoint, &bytes);
    preview(input: PreviewInput) -> Preview = e => e.preview(input);
    set_backend_selection(selection: BackendChoice) -> () = e => e.set_backend_selection(selection);
    save_preset(preset: Preset) -> () = e => e.save_preset(preset);
    delete_preset(id: String) -> () = e => e.delete_preset(&id);
    create_profile(name: String, copy_current: bool) -> String = e => e.create_profile(&name, copy_current);
    rename_profile(id: String, name: String) -> () = e => e.rename_profile(&id, &name);
    set_profile_restore(id: String, restore: Restore) -> () = e => e.set_profile_restore(&id, restore);
    delete_profile(id: String) -> () = e => e.delete_profile(&id);
    preview_switch(id: String) -> Vec<String> = e => e.preview_switch(&id);
    switch_profile(id: String, apply_available: bool) -> () = e => e.switch_profile(&id, apply_available);
    create_port(port: PortDef) -> String = e => e.create_port(port);
    rename_port(id: String, name: String) -> () = e => e.rename_port(&id, &name);
    delete_port(id: String, delete_routes: bool) -> () = e => e.delete_port(&id, delete_routes);
    set_port_muted(id: String, muted: bool) -> () = e => e.set_port_muted(&id, muted);
    create_piano_workspace(source: EndpointRef) -> Vec<String> = e => e.create_piano_workspace(source);
    monitor_fetch(after: u64, limit: usize) -> MonitorBatch = e => Ok(e.monitor_fetch(after, limit));
    monitor_clear() -> () = e => { e.monitor_clear(); Ok(()) };
    record_start(include_sysex: bool) -> () = e => e.record_start(include_sysex);
    record_stop() -> () = e => e.record_stop();
    play(destination: String, speed: f64, repeat: bool) -> () = e => e.play(&destination, speed, repeat);
    stop_playback() -> () = e => e.stop_playback();
    diagnostics_report() -> String = e => e.snapshot().map(|s| midi_hub_engine::diagnostics::report(&s));
}

#[tauri::command]
async fn save_settings(app: AppHandle, state: App<'_>, settings: Settings) -> Result<()> {
    let previous = state.engine.snapshot()?.config.settings;
    settings.validate().map_err(|m| MidiError::new(ErrorCode::ConfigInvalid, m))?;
    if previous.start_at_login != settings.start_at_login {
        lifecycle::apply_autostart(&app, settings.start_at_login)
            .map_err(|m| MidiError::new(ErrorCode::ConfigWriteFailed, format!("Start at sign-in could not be changed: {m}")))?;
    }
    let mut settings = settings;
    // A changed close behaviour is explained again.
    if previous.close_to_tray != settings.close_to_tray {
        settings.close_notice_shown = false;
    }
    state.engine.save_settings(settings.clone())?;
    lifecycle::apply_title_bar(&app, &settings);
    Ok(())
}

/// Returns false when the user cancels the dialog.
#[tauri::command]
async fn export_profile(app: AppHandle, state: App<'_>, id: String) -> Result<bool> {
    let name = state.engine.snapshot()?.config.profiles.iter().find(|p| p.id == id).map(|p| file_stem(&p.name));
    let Some(path) = save_dialog(&app, &format!("{}.midihub.json", name.unwrap_or_default()), "MIDI Hub profile", "json") else {
        return Ok(false);
    };
    state.engine.export_profile(&id, &path).map(|()| true)
}

#[tauri::command]
async fn preview_import(app: AppHandle, state: App<'_>) -> Result<Option<ImportPreview>> {
    let Some(path) = open_dialog(&app, "MIDI Hub profile", "json") else { return Ok(None) };
    let preview = state.engine.preview_import(&path)?;
    *state.pending_import.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
    Ok(Some(preview))
}

#[tauri::command]
async fn apply_import(state: App<'_>) -> Result<String> {
    let path = state.pending_import.lock().unwrap_or_else(|e| e.into_inner()).take();
    let path = path.ok_or_else(|| MidiError::new(ErrorCode::ProfileImportRejected, "preview a file first"))?;
    state.engine.apply_import(&path)
}

/// Save text the user previewed (diagnostics or monitor rows).
#[tauri::command]
async fn export_text(app: AppHandle, kind: String, content: String) -> Result<bool> {
    let (name, label, extension) = match kind.as_str() {
        "diagnostics" => ("midi-hub-diagnostics.json", "Diagnostic report", "json"),
        "monitorCsv" => ("midi-hub-monitor.csv", "CSV", "csv"),
        "port" => ("midi-hub-port.json", "Port configuration", "json"),
        "monitorJson" => ("midi-hub-monitor.json", "JSON", "json"),
        _ => return Err(MidiError::new(ErrorCode::ConfigInvalid, "unknown export type")),
    };
    if content.len() > MAX_EXPORT_BYTES {
        return Err(MidiError::new(ErrorCode::ConfigWriteFailed, "the export is too large"));
    }
    let Some(path) = save_dialog(&app, name, label, extension) else { return Ok(false) };
    write_atomic(&path, content.as_bytes()).map(|()| true)
}

#[tauri::command]
async fn recording_save(app: AppHandle, state: App<'_>) -> Result<bool> {
    let Some(path) = save_dialog(&app, "recording.midirec.json", "MIDI Hub recording", "json") else { return Ok(false) };
    state.engine.recording_save(&path).map(|()| true)
}

/// Returns `None` when the user cancels the dialog.
#[tauri::command]
async fn export_midi(app: AppHandle, state: App<'_>, kind: SmfType) -> Result<Option<SmfSummary>> {
    if state.engine.snapshot()?.recorder.events == 0 {
        return Err(MidiError::new(ErrorCode::MidiExportFailed, "there is nothing recorded"));
    }
    let Some(path) = save_dialog(&app, "recording.mid", "Standard MIDI File", "mid") else { return Ok(None) };
    state.engine.export_midi(&path, kind).map(Some)
}

#[tauri::command]
async fn recording_load(app: AppHandle, state: App<'_>) -> Result<Option<usize>> {
    let Some(path) = open_dialog(&app, "MIDI Hub recording", "json") else { return Ok(None) };
    state.engine.recording_load(&path).map(Some)
}

#[tauri::command]
async fn restart(app: AppHandle) -> Result<()> {
    lifecycle::restart(&app);
    Ok(())
}

#[tauri::command]
async fn quit(app: AppHandle) -> Result<()> {
    lifecycle::exit(&app);
    Ok(())
}

pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool {
    tauri::generate_handler![
        snapshot,
        refresh,
        save_route,
        delete_route,
        set_route_enabled,
        set_route_muted,
        set_paused,
        set_pc_sound,
        note_activity,
        panic_stop,
        reset_breaker,
        set_listening,
        send_test,
        preview,
        set_backend_selection,
        save_preset,
        delete_preset,
        create_profile,
        rename_profile,
        set_profile_restore,
        delete_profile,
        preview_switch,
        switch_profile,
        create_port,
        rename_port,
        delete_port,
        set_port_muted,
        create_piano_workspace,
        monitor_fetch,
        monitor_clear,
        record_start,
        record_stop,
        play,
        stop_playback,
        diagnostics_report,
        save_settings,
        export_profile,
        preview_import,
        apply_import,
        export_text,
        recording_save,
        export_midi,
        recording_load,
        quit,
        restart,
    ]
}
