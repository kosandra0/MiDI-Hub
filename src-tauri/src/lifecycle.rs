//! Tray, window visibility, close behaviour, startup and exit.
use crate::{AppState, AUTOSTART_ARGUMENT};
use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};
use midi_hub_engine::config::{Settings, TitleBar};
#[cfg(test)]
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::route::PC_SYNTH;
use midi_hub_engine::engine::runtime::{Engine, EngineState, RouteState, Snapshot};
use std::sync::mpsc::Receiver;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

const TRAY: &str = "main";
const VISIBILITY_EVENT: &str = "window-visibility";
pub const CHANGED_EVENT: &str = "engine-changed";

struct TrayItems {
    status: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    sound: CheckMenuItem<Wry>,
}

#[derive(Clone, Copy, PartialEq)]
enum Health {
    Ready,
    Degraded,
    Paused,
    Error,
}

fn health(s: Option<&Snapshot>) -> (Health, String) {
    let Some(s) = s else { return (Health::Error, "Error: the engine is not responding".into()) };
    let problem = |r: RouteState| matches!(r, RouteState::Tripped | RouteState::Unavailable);
    if s.routes.iter().any(|r| problem(r.state)) {
        (Health::Error, "Error: a route needs attention".into())
    } else if s.paused {
        (Health::Paused, "Paused".into())
    } else if s.state == EngineState::Degraded {
        (Health::Degraded, "Degraded: some routes are unavailable".into())
    } else {
        let active = s.routes.iter().filter(|r| r.state == RouteState::Active).count();
        (Health::Ready, format!("Ready: {active} active route(s)"))
    }
}

/// `None`: no route plays through the PC's synth. Otherwise whether any of them
/// is unmuted.
fn pc_sound(s: &Snapshot) -> Option<bool> {
    let profile = s.config.profiles.iter().find(|p| p.id == s.config.active_profile_id)?;
    let mut routes = profile.routes.iter().filter(|r| r.destination.name == PC_SYNTH).peekable();
    routes.peek()?;
    Some(routes.any(|r| r.enabled && !r.muted))
}

/// What a tray menu item still needs from the application after the engine part.
#[derive(Debug, PartialEq)]
enum TrayRequest {
    Done,
    Open,
    Exit,
}

fn tray_action(engine: &Engine, id: &str) -> TrayRequest {
    match id {
        "open" => return TrayRequest::Open,
        "exit" => return TrayRequest::Exit,
        "pause" => {
            if let Ok(s) = engine.snapshot() {
                let _ = engine.set_paused(!s.paused);
            }
        }
        "sound" => {
            if let Ok(Some(on)) = engine.snapshot().map(|s| pc_sound(&s)) {
                let _ = engine.set_pc_sound(!on);
            }
        }
        "panic" => {
            let _ = engine.panic(None);
        }
        _ => {}
    }
    TrayRequest::Done
}

/// What closing the window should do.
#[derive(Debug, PartialEq)]
enum CloseStep {
    ExplainThenHide,
    Hide,
    AskThenExit,
    Exit,
}

fn on_close(s: &Settings) -> CloseStep {
    match (s.close_to_tray, s.close_notice_shown) {
        (true, false) => CloseStep::ExplainThenHide,
        (true, true) => CloseStep::Hide,
        (false, false) => CloseStep::AskThenExit,
        (false, true) => CloseStep::Exit,
    }
}

/// Status is shown by shape as well as colour: dot, bars or square.
fn badge(base: &Image<'_>, health: Health) -> Image<'static> {
    let (w, h) = (base.width() as i32, base.height() as i32);
    let mut pixels = base.rgba().to_vec();
    if health != Health::Ready {
        let colour: [u8; 3] = match health {
            Health::Degraded => [232, 170, 60],
            Health::Paused => [190, 196, 204],
            _ => [214, 80, 70],
        };
        let size = w * 9 / 20;
        let (left, top) = (w - size, h - size);
        for y in top..h {
            for x in left..w {
                let (dx, dy) = (x - left, y - top);
                let inside = match health {
                    Health::Degraded => {
                        let r = size as f32 / 2.0;
                        (dx as f32 - r + 0.5).powi(2) + (dy as f32 - r + 0.5).powi(2) <= r * r
                    }
                    Health::Paused => dx < size * 2 / 5 || dx >= size * 3 / 5,
                    _ => true,
                };
                if inside {
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i..i + 4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
                }
            }
        }
    }
    Image::new_owned(pixels, w as u32, h as u32)
}

pub fn setup(app: &AppHandle, changed: Receiver<()>) -> Result<(), Box<dyn std::error::Error>> {
    let item = |id: &str, text: &str, enabled: bool| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let status = item("status", "Starting…", false)?;
    let pause = item("pause", "Pause routing", true)?;
    let sound = CheckMenuItem::with_id(app, "sound", "PC sound", false, false, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &item("open", "Open MIDI Hub", true)?,
            &status,
            &PredefinedMenuItem::separator(app)?,
            &pause,
            &sound,
            &item("panic", "Panic (all notes off)", true)?,
            &PredefinedMenuItem::separator(app)?,
            &item("exit", "Exit and stop routing", true)?,
        ],
    )?;
    let icon = app.default_window_icon().cloned().ok_or("missing application icon")?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon.clone())
        .tooltip("MIDI Hub")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let app = app.clone();
            let id = event.id().as_ref().to_string();
            // Engine calls wait for the engine thread: keep them off the UI loop.
            std::thread::spawn(move || {
                let engine = app.state::<AppState>().engine.clone();
                match tray_action(&engine, &id) {
                    TrayRequest::Open => show_main(&app),
                    TrayRequest::Exit => exit(&app),
                    TrayRequest::Done => {}
                }
            });
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;

    let items = TrayItems { status, pause, sound };
    let handle = app.clone();
    let base = icon.to_owned();
    std::thread::Builder::new().name("tray-status".into()).spawn(move || {
        let mut shown = None;
        loop {
            let engine = handle.state::<AppState>().engine.clone();
            let snapshot = engine.snapshot().ok();
            let (state, text) = health(snapshot.as_ref());
            let paused = snapshot.as_ref().is_some_and(|s| s.paused);
            let sound = snapshot.as_ref().and_then(pc_sound);
            // Clicking a ticked item flips its tick, so it is set on every pass.
            let _ = items.sound.set_enabled(sound.is_some());
            let _ = items.sound.set_checked(sound == Some(true));
            if shown.as_ref() != Some(&(text.clone(), paused)) {
                let _ = items.status.set_text(&text);
                let _ = items.pause.set_text(if paused { "Resume routing" } else { "Pause routing" });
                if let Some(tray) = handle.tray_by_id(TRAY) {
                    let _ = tray.set_icon(Some(badge(&base, state)));
                    let _ = tray.set_tooltip(Some(format!("MIDI Hub — {text}")));
                }
                shown = Some((text, paused));
            }
            let _ = handle.emit(CHANGED_EVENT, ());
            // Sleeps until the engine reports a change; coalesces bursts.
            if changed.recv().is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            if engine.snapshot().is_ok_and(|s| s.routes.iter().any(|r| r.state == RouteState::Unresolved)) {
                // Let Windows settle, then see whether only a restart would help.
                std::thread::sleep(std::time::Duration::from_millis(2500));
                let _ = engine.check_stale_devices();
            }
        }
    })?;

    startup(app);
    Ok(())
}

fn startup(app: &AppHandle) {
    let engine = app.state::<AppState>().engine.clone();
    let Ok(snapshot) = engine.snapshot() else {
        show_main(app);
        return;
    };
    let mut settings = snapshot.config.settings;
    apply_title_bar(app, &settings);
    // The registry is the truth for "start at sign-in".
    if let Ok(Ok(enabled)) = autostart(app).map(|a| a.is_enabled()) {
        if enabled != settings.start_at_login {
            settings.start_at_login = enabled;
            let _ = engine.save_settings(settings.clone());
        }
    }
    // "Start minimised" applies to every launch.
    if !settings.start_minimized {
        show_main(app);
    }
}

pub fn apply_title_bar(app: &AppHandle, settings: &Settings) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_decorations(settings.title_bar == TitleBar::System);
    }
}

/// Always the current user's startup list, even when run as administrator: a
/// machine-wide entry outlives the uninstaller and cannot be switched off later.
fn autostart_builder(app_name: &str, exe: &str) -> AutoLaunchBuilder {
    let mut builder = AutoLaunchBuilder::new();
    builder.set_app_name(app_name).set_app_path(exe).set_args(&[AUTOSTART_ARGUMENT]);
    builder.set_windows_enable_mode(WindowsEnableMode::CurrentUser);
    builder
}

fn autostart(app: &AppHandle) -> Result<AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    autostart_builder(&app.package_info().name, &exe.display().to_string()).build().map_err(|e| e.to_string())
}

/// Enable or disable autostart and confirm the result with the OS.
pub fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let launcher = autostart(app)?;
    if launcher.is_enabled().map_err(|e| e.to_string())? != enabled {
        if enabled { launcher.enable() } else { launcher.disable() }.map_err(|e| e.to_string())?;
    }
    if launcher.is_enabled().map_err(|e| e.to_string())? != enabled {
        return Err("Windows did not accept the change".into());
    }
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit(VISIBILITY_EVENT, true);
    }
}

fn hide_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit(VISIBILITY_EVENT, false);
        let _ = window.hide();
    }
}

/// Follow the close-to-tray setting, explaining it the first time.
pub fn close_requested(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let engine = app.state::<AppState>().engine.clone();
        let Ok(snapshot) = engine.snapshot() else { return exit(&app) };
        let mut settings = snapshot.config.settings;
        let step = on_close(&settings);
        if matches!(step, CloseStep::ExplainThenHide | CloseStep::AskThenExit) {
            let (text, buttons) = if settings.close_to_tray {
                (
                    "MIDI Hub will stay in the notification area and keep routing. Use Exit in the tray menu to stop it. You can change this in Settings.",
                    MessageDialogButtons::Ok,
                )
            } else {
                (
                    "Closing the window exits MIDI Hub and stops all routing. You can change this in Settings.",
                    MessageDialogButtons::OkCancelCustom("Exit".into(), "Cancel".into()),
                )
            };
            let accepted = app.dialog().message(text).title("MIDI Hub").buttons(buttons).blocking_show();
            if !accepted && !settings.close_to_tray {
                return;
            }
            settings.close_notice_shown = true;
            let _ = engine.save_settings(settings.clone());
        }
        if settings.close_to_tray {
            hide_main(&app);
        } else {
            exit(&app);
        }
    });
}

/// Start a new process, which reads a current device list.
pub fn restart(app: &AppHandle) {
    app.state::<AppState>().engine.shutdown();
    // Release the single-instance lock before the new process asks for it.
    tauri_plugin_single_instance::destroy(app);
    app.restart();
}

/// Stop routing, release devices and ports, then end the process.
pub fn exit(app: &AppHandle) {
    app.state::<AppState>().engine.shutdown();
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_at_sign_in_is_registered_for_the_current_user_only() {
        let builder = autostart_builder("MIDI Hub", r"C:Appsmidi-hub.exe");
        assert_eq!(builder.windows_enable_mode, WindowsEnableMode::CurrentUser);
        assert_eq!(builder.args, Some(vec![AUTOSTART_ARGUMENT.to_string()]));
    }
}

#[cfg(test)]
mod tray_tests {
    use super::*;
    use midi_hub_engine::backend::fake::FakeBackend;
    use midi_hub_engine::core::Endpoint;
    use midi_hub_engine::engine::runtime::{Engine, EngineOptions};
    use std::sync::Arc;

    fn engine(fake: &FakeBackend) -> Arc<Engine> {
        Engine::start(EngineOptions {
            config_dir: None,
            backends: vec![Box::new(fake.clone())],
            power_events: false,
            port_verifier: None,
            on_change: None,
        })
        .expect("engine")
    }
    fn route(engine: &Engine, from: &Endpoint, to: &Endpoint) -> String {
        let mut r = Route::new(&to.name, from.to_ref(), to.to_ref());
        r.id = String::new();
        engine.save_route(r).expect("route").id
    }
    fn now(engine: &Engine) -> Snapshot {
        engine.snapshot().expect("snapshot")
    }

    #[test]
    fn menu_items_do_what_they_say() {
        let fake = FakeBackend::new();
        let key = fake.add_input("Keys");
        let synth = fake.add_output(PC_SYNTH);
        let app = fake.add_output("App");
        let engine = engine(&fake);
        route(&engine, &key, &app);
        assert_eq!(pc_sound(&now(&engine)), None);
        assert_eq!(tray_action(&engine, "sound"), TrayRequest::Done);
        let id = route(&engine, &key, &synth);
        assert_eq!(pc_sound(&now(&engine)), Some(true));

        assert_eq!(tray_action(&engine, "pause"), TrayRequest::Done);
        assert!(now(&engine).paused);
        assert_eq!(health(Some(&now(&engine))).1, "Paused");
        assert_eq!(tray_action(&engine, "pause"), TrayRequest::Done);
        assert!(!now(&engine).paused);
        assert_eq!(health(Some(&now(&engine))).1, "Ready: 2 active route(s)");

        tray_action(&engine, "sound");
        assert_eq!(pc_sound(&now(&engine)), Some(false));
        tray_action(&engine, "sound");
        assert_eq!(pc_sound(&now(&engine)), Some(true));
        engine.set_route_enabled(&id, false, false).expect("disable");
        assert_eq!(pc_sound(&now(&engine)), Some(false), "a disabled route plays nothing");
        tray_action(&engine, "sound");
        assert_eq!(pc_sound(&now(&engine)), Some(true));

        // Pausing above already sent its own panic: let that finish first.
        let settle = || std::thread::sleep(std::time::Duration::from_millis(300));
        settle();
        fake.clear_sent();
        tray_action(&engine, "panic");
        settle();
        assert_eq!(fake.sent(&synth.id).len(), 48);
        assert_eq!(tray_action(&engine, "open"), TrayRequest::Open);
        assert_eq!(tray_action(&engine, "exit"), TrayRequest::Exit);
        assert_eq!(tray_action(&engine, "status"), TrayRequest::Done);
    }

    #[test]
    fn closing_the_window_follows_the_setting_and_explains_it_once() {
        let mut s = Settings { close_to_tray: true, close_notice_shown: false, ..Settings::default() };
        assert_eq!(on_close(&s), CloseStep::ExplainThenHide);
        s.close_notice_shown = true;
        assert_eq!(on_close(&s), CloseStep::Hide);
        s.close_to_tray = false;
        assert_eq!(on_close(&s), CloseStep::Exit);
        s.close_notice_shown = false;
        assert_eq!(on_close(&s), CloseStep::AskThenExit);
    }
}
