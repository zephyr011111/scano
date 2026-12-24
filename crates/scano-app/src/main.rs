#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod settings;
mod theme;
mod icons;
mod overlay;
mod pin;
mod popup;
mod ocr_popup;
mod selector;
use popup::PopupState;

enum WindowKind {
    Settings(settings::SettingsState),
    Pane(Pane),
    Popup(PopupState),
    Ocr(ocr_popup::OcrState),
}
mod pipeline;
use iced::{
    Element, Event, Point, Subscription, Task, keyboard, mouse, window,
};
use image::RgbaImage;
use overlay::{Pane, Sheet};
use pipeline::Output;
use scano_core::{config::AppConfig, ipc::IpcCommand::{self, *}};
#[cfg(not(windows))]
use scano_platform::capture::capture_screen;
use scano_platform::{
    PlatformError, clipboard::SystemClipboard, ipc::*, tray::TrayAction,
};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::mpsc;
use Action::*;

fn parse(args: &[String]) -> Result<Option<IpcCommand>, &'static str> {
    let usage = "用法: scano [daemon|capture|ocr|translate|settings|quit]";
    if args.len() > 1 { return Err(usage) }
    Ok(match args.first().map(String::as_str) {
            None => {
                #[cfg(windows)]
                { Some(ToggleTextPopup) }
                #[cfg(not(windows))]
                { None }
            }
            Some("daemon") => None,
            Some("capture") => Some(CaptureTranslate),
            Some("ocr") => Some(CaptureOcr),
            Some("translate") => Some(ToggleTextPopup),
            Some("settings") => Some(OpenSettings),
            Some("quit") => Some(Quit),
            _ => return Err(usage),
        })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("_select") {
        let [_, path, w, h] = args.as_slice() else {
            std::process::exit(2);
        };
        let (w, h): (u32, u32) = (w.parse()?, h.parse()?);
        selector::run(std::path::Path::new(path), w, h)?;
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("_ocr_worker") {
        let dir = args
            .get(1)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(scano_ocr::default_ocr_models_dir);
        scano_ocr::run_ocr_worker(&dir)?;
        return Ok(());
    }
    let cmd = parse(&args)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    #[cfg(any(target_os = "linux", windows))]
    let path = default_socket_path();
    #[cfg(not(any(target_os = "linux", windows)))]
    let path = std::path::PathBuf::from("scano.sock");
    if let Some(c) = cmd {
        match rt.block_on(send_command(&path, &c)) {
            Ok(()) => return Ok(()),
            Err(PlatformError::Io(e)) if
                matches!(c,CaptureTranslate|CaptureOcr|ToggleTextPopup|OpenSettings) &&
                    matches!(e.kind(),std::io::ErrorKind::NotFound|std::io::ErrorKind::ConnectionRefused)
                => (),
            Err(e) => return Err(e.into()),
        }
    }
    let server =
        match rt.block_on(IpcServer::bind(&path)) {
            Ok(s) => s,
            Err(PlatformError::AlreadyRunning) => {
                if let Some(c) = cmd { rt.block_on(send_command(path, &c))? }
                eprintln!("Scano 已在运行");
                return Ok(())
            }
            Err(e) => return Err(e.into()),
        };
    let (tx, rx) = mpsc::unbounded_channel();
    if let Some(c) = cmd { tx.send(c)? }
    let ipc = tx.clone();
    let cmd_tx = tx.clone();
    rt.spawn(async move
            {
            if let Err(e) = server.accept_loop(ipc).await {
                eprintln!("IPC: {e}")
            }
        });
    let (tray_tx, mut tray_actions) = mpsc::unbounded_channel();
    rt.spawn(async move {
        while let Some(a) = tray_actions.recv().await {
            let cmd = match a {
                TrayAction::CaptureTranslate => CaptureTranslate,
                TrayAction::CaptureOcr => CaptureOcr,
                TrayAction::ToggleTextPopup => ToggleTextPopup,
                TrayAction::OpenSettings => OpenSettings,
                TrayAction::Quit => Quit,
            };
            if tx.send(cmd).is_err() {
                break;
            }
        }
    });
    #[cfg(not(windows))]
    {
        let tray_tx = tray_tx.clone();
        rt.spawn(async move {
            let _handle = match scano_platform::tray::spawn_tray(tray_tx).await {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("警告：托盘不可用 {e}");
                    return;
                }
            };
            std::future::pending::<()>().await;
        });
    }
    rt.spawn(async {
        pipeline::warmup_network().await;
    });
    let rx = Arc::new(tokio::sync::Mutex::new(rx));
    iced::daemon(
        move || boot(rx.clone(), tray_tx.clone(), cmd_tx.clone()),
        App::update,
        App::view,
    )
        .default_font(theme::ui_font())
        .title(|app: &App, id: window::Id| match app.windows.get(&id) {
            Some(WindowKind::Settings(_)) => "Scano Settings".into(),
            Some(WindowKind::Popup(_)) => "Scano Translate".into(),
            Some(WindowKind::Ocr(_)) => "Scano OCR".into(),
            _ => "Scano".into(),
        })
        .theme(|app: &App, id: window::Id| match app.windows.get(&id) {
            Some(WindowKind::Pane(p)) if p.screen.is_none() => {
                theme::pin_theme()
            }
            Some(WindowKind::Pane(_)) => theme::overlay_theme(),
            Some(WindowKind::Settings(_) | WindowKind::Popup(_) | WindowKind::Ocr(_))
                if theme::uses_custom_window_chrome() =>
            {
                theme::pin_theme()
            }
            _ => theme::app_theme(),
        })
        .subscription(App::subscription)
        .run()?;
    Ok(())
}

#[derive(Debug,Clone,Copy)]
enum Action {
    Compare,
    ToPopup,
    RightClose,
    CopyText,
    CopySource,
    CopySelection,
    CopyImage,
    Save,
    Close,
    Switch,
    ToggleEngineMenu,
    SelectEngine(usize),
    Pin,
    Drag,
    ClearSelection,
    Hover(bool),
    Zoom(f32),
    Select([u32; 4]),
    Down(Point),
    Move(Point),
    Up(Point),
}
#[derive(Clone,Debug)]
enum Msg {
    Settings(window::Id, settings::Event),
    Command(IpcCommand),
    Captured(bool, Result<Option<(Arc<RgbaImage>, f32, Option<[u32; 4]>)>, String>),
    Partial(window::Id, Box<pipeline::Document>),
    Done(window::Id, Result<Output, String>),
    Do(window::Id, Action),
    Popup(window::Id, popup::Event),
    Ocr(window::Id, ocr_popup::Event),
    Key(window::Id, keyboard::Key, keyboard::key::Physical, keyboard::Modifiers),
    OverlayReady,
    ResizeDrag(window::Id, window::Direction),
    SplitCursor(window::Id, f32),
    SplitRelease(window::Id),
    Rescaled(window::Id, f32),
    WindowResized(window::Id, iced::Size),
    WindowFocus(window::Id, bool),
    Closed(window::Id),
    #[cfg(windows)]
    WinOverlayStarted(bool, Result<WinOverlayStartSlot, String>),
    #[cfg(windows)]
    WinOverlayEvent(scano_win::overlay_host::OverlayEvent),
    #[cfg(windows)]
    WinOverlayPartial(Box<pipeline::Document>),
    #[cfg(windows)]
    WinOverlayDone(Result<Output, String>),
    #[cfg(windows)]
    WinOverlaySaved(Result<String, String>),
    #[cfg(windows)]
    WinOverlayClose,
}

#[cfg(windows)]
struct WinOverlayLaunch {
    host: scano_win::overlay_host::WinOverlayHost,
    events: mpsc::UnboundedReceiver<scano_win::overlay_host::OverlayEvent>,
    image: Arc<RgbaImage>,
    origin_phys: (i32, i32),
    scale_factor: f32,
}

#[cfg(windows)]
#[derive(Clone)]
struct WinOverlayStartSlot(Arc<std::sync::Mutex<Option<WinOverlayLaunch>>>);

#[cfg(windows)]
impl std::fmt::Debug for WinOverlayStartSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WinOverlayStartSlot(..)")
    }
}

#[cfg(windows)]
struct WinOverlaySession {
    host: scano_win::overlay_host::WinOverlayHost,
    image: Arc<RgbaImage>,
    origin_phys: (i32, i32),
    scale_factor: f32,
    region: Option<[u32; 4]>,
    ocr: bool,
    index: usize,
    sheet: Option<Sheet>,
}

fn matches_pin_hotkey(spec: &str, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut need_ctrl = false;
    let mut need_alt = false;
    let mut need_shift = false;
    let mut need_logo = false;
    let mut token: Option<&str> = None;
    for part in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => need_ctrl = true,
            "alt" => need_alt = true,
            "shift" => need_shift = true,
            "super" | "meta" | "win" | "cmd" => need_logo = true,
            _ => token = Some(part),
        }
    }
    if modifiers.control() != need_ctrl
        || modifiers.alt() != need_alt
        || modifiers.shift() != need_shift
        || modifiers.logo() != need_logo
    {
        return false;
    }
    let Some(tok) = token else {
        return false;
    };
    use keyboard::{Key, key::Named};
    match (tok.to_ascii_lowercase().as_str(), key.as_ref()) {
        ("enter" | "return", Key::Named(Named::Enter)) => true,
        ("space", Key::Named(Named::Space)) => true,
        ("tab", Key::Named(Named::Tab)) => true,
        ("f1", Key::Named(Named::F1)) => true,
        ("f2", Key::Named(Named::F2)) => true,
        ("f3", Key::Named(Named::F3)) => true,
        ("f4", Key::Named(Named::F4)) => true,
        ("f5", Key::Named(Named::F5)) => true,
        ("f6", Key::Named(Named::F6)) => true,
        ("f7", Key::Named(Named::F7)) => true,
        ("f8", Key::Named(Named::F8)) => true,
        ("f9", Key::Named(Named::F9)) => true,
        ("f10", Key::Named(Named::F10)) => true,
        ("f11", Key::Named(Named::F11)) => true,
        ("f12", Key::Named(Named::F12)) => true,
        (t, Key::Character(c)) => c.eq_ignore_ascii_case(t),
        _ => false,
    }
}

#[cfg(windows)]
async fn launch_win_overlay(ocr: bool, pin_hotkey: String) -> Result<WinOverlayStartSlot, String> {
    tokio::task::spawn_blocking(move || {
        let frame = scano_win::capture::capture_primary_bgra()?;
        let scale = frame.scale_factor.max(0.5);
        let loading = if ocr { "识别中…".to_string() } else { "翻译中…".to_string() };
        let (host, rx) = scano_win::overlay_host::launch_overlay(
            frame.bgra.clone(),
            frame.bounds,
            scale,
            loading,
            pin_hotkey,
        )?;
        let rgba = scano_win::color::bgra_to_rgba(&frame.bgra);
        let image = RgbaImage::from_raw(frame.bounds.width, frame.bounds.height, rgba)
            .ok_or_else(|| "captured RGBA buffer size mismatch".to_string())?;
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("scano-win-overlay-bridge".to_string())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    let is_closed = matches!(ev, scano_win::overlay_host::OverlayEvent::Closed);
                    if ev_tx.send(ev).is_err() || is_closed {
                        break;
                    }
                }
            })
            .map_err(|e| format!("spawn overlay bridge: {e}"))?;
        Ok(WinOverlayStartSlot(Arc::new(std::sync::Mutex::new(Some(
            WinOverlayLaunch {
                host,
                events: ev_rx,
                image: Arc::new(image),
                origin_phys: (frame.bounds.x, frame.bounds.y),
                scale_factor: scale,
            },
        )))))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(windows))]
type SelectorHold = tokio::process::ChildStdin;
#[cfg(windows)]
type SelectorHold = scano_win::selector::SelectorHold;

static SELECTOR_HOLD: std::sync::Mutex<Option<SelectorHold>> =
    std::sync::Mutex::new(None);

fn release_selector() {
    if let Ok(mut guard) = SELECTOR_HOLD.lock() {
        guard.take();
    }
}

#[cfg(target_os = "linux")]
static ANIM_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANIM_GUARD: std::sync::OnceLock<
    tokio::sync::Mutex<Option<(u64, scano_platform::gnome_anim::MutterAnimGuard)>>,
> = std::sync::OnceLock::new();

#[cfg(target_os = "linux")]
async fn acquire_anim_guard() {
    let token = ANIM_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let slot = ANIM_GUARD.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut locked = slot.lock().await;
    if let Some((old_token, _)) = locked.as_mut() {
        *old_token = token;
        return;
    }
    if let Some(guard) = scano_platform::gnome_anim::MutterAnimGuard::acquire().await {
        *locked = Some((token, guard));
    }
}

#[cfg(target_os = "linux")]
fn schedule_release_anim(delay_ms: u64) -> Task<Msg> {
    let token = ANIM_GEN.load(std::sync::atomic::Ordering::SeqCst);
    Task::future(async move {
        if delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        if ANIM_GEN.load(std::sync::atomic::Ordering::SeqCst) != token {
            return;
        }
        if let Some(slot) = ANIM_GUARD.get() {
            let guard = {
                let mut locked = slot.lock().await;
                if locked.as_ref().is_some_and(|(t, _)| *t == token) {
                    locked.take().map(|(_, g)| g)
                } else {
                    None
                }
            };
            if let Some(g) = guard {
                g.release().await;
            }
        }
    })
    .discard()
}

#[cfg(not(target_os = "linux"))]
fn schedule_release_anim(_delay_ms: u64) -> Task<Msg> {
    Task::none()
}

#[cfg(not(windows))]
async fn capture_and_select() -> Result<Option<(Arc<RgbaImage>, f32, Option<[u32; 4]>)>, String> {
    #[cfg(windows)]
    {
        return tokio::task::spawn_blocking(|| {
            let frame = scano_win::capture::capture_primary_bgra()?;
            let scale = frame.scale_factor.max(0.5);
            let (region, hold) =
                scano_win::selector::select_region(frame.bgra.clone(), frame.bounds)?;
            let Some(region) = region else {
                drop(hold);
                return Ok(None);
            };
            let rgba = scano_win::color::bgra_to_rgba(&frame.bgra);
            let image = RgbaImage::from_raw(frame.bounds.width, frame.bounds.height, rgba)
                .ok_or_else(|| "captured RGBA buffer size mismatch".to_string())?;
            if let Ok(mut guard) = SELECTOR_HOLD.lock() {
                *guard = Some(hold);
            }
            Ok(Some((Arc::new(image), scale, Some(region))))
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
    let screen = match tokio::time::timeout(
        std::time::Duration::from_secs(15),
        capture_screen(),
    )
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err("截屏超时".into()),
    };
    let scale = screen.scale_factor.max(0.5);
    let img = Arc::new(screen.image);
    #[cfg(target_os = "linux")]
    acquire_anim_guard().await;
    let (w, h) = (screen.width, screen.height);
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = {
        #[cfg(target_os = "linux")]
        {
            let shm = std::path::PathBuf::from("/dev/shm");
            if shm.is_dir() { shm } else { std::env::temp_dir() }
        }
        #[cfg(not(target_os = "linux"))]
        {
            std::env::temp_dir()
        }
    };
    let tmp = dir.join(format!("scano-sel-{}-{seq}.rgba", std::process::id()));
    let img_write = img.clone();
    let tmp_write = tmp.clone();
    tokio::task::spawn_blocking(move || std::fs::write(&tmp_write, img_write.as_raw()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = tokio::process::Command::new(exe)
        .args(["_select", &tmp.to_string_lossy(), &w.to_string(), &h.to_string()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().ok_or("selector stdout unavailable")?;
    let mut reader = tokio::io::BufReader::new(stdout);
    let mut line = String::new();
    use tokio::io::AsyncBufReadExt;
    let read_res = reader.read_line(&mut line).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    let nums: Vec<u32> = line
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    if read_res.is_ok() && nums.len() == 4 {
        // Keep stdin open so the selector keeps covering the desktop until our
        // fullscreen overlay has rendered its first frame.
        if let Ok(mut guard) = SELECTOR_HOLD.lock() {
            *guard = stdin;
        }
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(Some((img, scale, Some([nums[0], nums[1], nums[2], nums[3]]))))
    } else {
        drop(stdin);
        let _ = child.kill().await;
        Ok(None)
    }
    }
}

fn events() -> Subscription<Msg> {
    iced::event::listen_with(|event, _, id|
            {
                let a =
                    match event {
                        Event::Window(window::Event::Focused) =>
                            return Some(Msg::WindowFocus(id, true)),
                        Event::Window(window::Event::Unfocused) =>
                            return Some(Msg::WindowFocus(id, false)),
                        Event::Window(window::Event::Resized(size)) =>
                            return Some(Msg::WindowResized(id, size)),
                        Event::Window(window::Event::Rescaled(factor)) =>
                            return Some(Msg::Rescaled(id, factor)),
                        Event::Window(window::Event::Closed) =>
                            return Some(Msg::Closed(id)),
                        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))
                            => RightClose,
                        Event::Mouse(mouse::Event::WheelScrolled { delta }) =>
                            match delta {
                                mouse::ScrollDelta::Lines { y, .. } |
                                    mouse::ScrollDelta::Pixels { y, .. } if y != 0. => Zoom(y),
                                _ => return None,
                            },
                        Event::Keyboard(keyboard::Event::KeyPressed {
                            key, physical_key, modifiers, repeat: false, .. }) =>
                            return Some(Msg::Key(id, key, physical_key, modifiers)),
                        _ => return None,
                    };
                Some(Msg::Do(id, a))
            })
}

fn split_drag_events() -> Subscription<Msg> {
    iced::event::listen_with(|event, _, id| match event {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(Msg::SplitCursor(id, position.x))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Msg::SplitRelease(id))
        }
        _ => None,
    })
}

pub(crate) fn app_window_icon() -> Option<window::Icon> {
    let (rgba, w, h) = scano_platform::tray::app_icon_rgba(64)?;
    window::icon::from_rgba(rgba, w, h).ok()
}

fn restore_window(id: window::Id, pinned: bool) -> Task<Msg> {
    let target_level = if pinned {
        window::Level::AlwaysOnTop
    } else {
        window::Level::Normal
    };
    window::minimize(id, false)
        .chain(window::set_level(id, window::Level::AlwaysOnTop))
        .chain(window::gain_focus(id))
        .chain(window::set_level(id, target_level))
}

struct App {
    windows: HashMap<window::Id, WindowKind>,
    geometry: popup::Geometry,
    popup_focused: bool,
    settings_size: Option<iced::Size>,
    ocr_size: Option<iced::Size>,
    clipboard: Option<SystemClipboard>,
    cfg: Arc<AppConfig>,
    capturing: bool,
    capturing_since: Option<std::time::Instant>,
    #[cfg(windows)]
    _tray: Option<scano_platform::tray::WindowsTrayHandle>,
    #[cfg(windows)]
    hotkeys: Option<scano_platform::hotkeys::WindowsHotkeyManager>,
    #[cfg(windows)]
    win_overlay: Option<WinOverlaySession>,
}

fn boot(
    rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<IpcCommand>>>,
    #[allow(unused_variables)] tray_tx: mpsc::UnboundedSender<TrayAction>,
    #[allow(unused_variables)] cmd_tx: mpsc::UnboundedSender<IpcCommand>,
) -> (App, Task<Msg>) {
    let mut cfg =
        AppConfig::default_path().and_then(AppConfig::load).unwrap_or_else(|e|
                {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        eprintln!("配置读取失败 {e}")
                    }
                    AppConfig::default()
                });
    // Remove retired TransmartFree / IcibaFree profiles from existing user configs.
    cfg.translate_profiles.retain(|p| {
        !matches!(
            p.provider,
            scano_core::config::TranslateProviderKind::TransmartFree
                | scano_core::config::TranslateProviderKind::IcibaFree
        )
    });
    cfg.popup_enabled_ids
        .retain(|id| cfg.translate_profiles.iter().any(|p| &p.id == id));
    if !cfg
        .translate_profiles
        .iter()
        .any(|p| p.id == cfg.screenshot_default_id)
        && let Some(first) = cfg.translate_profiles.first()
    {
        cfg.screenshot_default_id = first.id.clone();
    }
    // Ensure active built-in keyless providers are available on existing configs.
    for (id, kind) in [
        ("volcengine", scano_core::config::TranslateProviderKind::VolcengineFree),
        ("youdao_web", scano_core::config::TranslateProviderKind::YoudaoWebFree),
    ] {
        if !cfg.translate_profiles.iter().any(|p| p.provider == kind) {
            cfg.translate_profiles.push(scano_core::config::Profile::new(id, kind));
        }
    }
    for id in &mut cfg.popup_enabled_ids {
        if id == "bilibili" {
            *id = "volcengine".into();
        }
    }
    scano_core::config::set_runtime_proxy(cfg.general.proxy_mode, &cfg.general.custom_proxy);
    std::thread::spawn(pipeline::warmup);
    let commands =
        iced::futures::stream::unfold(rx,
            |rx|
                async move
                    { let c = rx.lock().await.recv().await?; Some((c, rx)) });
    #[cfg(windows)]
    let _tray = scano_platform::tray::init_tray(tray_tx)
        .inspect_err(|e| eprintln!("警告：托盘不可用 {e}"))
        .ok();
    #[cfg(windows)]
    let hotkeys = match scano_platform::hotkeys::init_hotkeys(cmd_tx, &cfg.hotkeys) {
        Ok((hm, errs)) => {
            for e in errs {
                eprintln!("警告：{e}");
            }
            Some(hm)
        }
        Err(e) => {
            eprintln!("警告：全局快捷键不可用 {e}");
            None
        }
    };
    let geometry = popup::Geometry {
        size: cfg.general.popup_size.map(|[w, h]| iced::Size::new(w, h)),
        position: None,
    };
    let settings_size = cfg.general.settings_size.map(|[w, h]| iced::Size::new(w, h));
    let ocr_size = cfg.general.ocr_size.map(|[w, h]| iced::Size::new(w, h));
    (App {
            windows: HashMap::new(),
            geometry,
            popup_focused: false,
            settings_size,
            ocr_size,
            clipboard: SystemClipboard::new().inspect_err(|e|
                        eprintln!("{e}")).ok(),
            cfg: Arc::new(cfg),
            capturing: false,
            capturing_since: None,
            #[cfg(windows)]
            _tray,
            #[cfg(windows)]
            hotkeys,
            #[cfg(windows)]
            win_overlay: None,
        }, Task::run(commands, Msg::Command))
}

fn resizable_frame<'a>(id: window::Id, content: Element<'a, Msg>) -> Element<'a, Msg> {
    use iced::Length::Fill;
    use iced::mouse::Interaction;
    use iced::widget::{column, mouse_area, row, space, stack};
    use iced::window::Direction::*;

    const EDGE: f32 = 6.0;
    const CORNER: f32 = 10.0;

    let handle = |dir: window::Direction, w: iced::Length, h: iced::Length, cursor: Interaction| {
        mouse_area(space().width(w).height(h))
            .on_press(Msg::ResizeDrag(id, dir))
            .interaction(cursor)
    };

    let top = row![
        handle(NorthWest, CORNER.into(), EDGE.into(), Interaction::ResizingDiagonallyDown),
        handle(North, Fill, EDGE.into(), Interaction::ResizingVertically),
        handle(NorthEast, CORNER.into(), EDGE.into(), Interaction::ResizingDiagonallyUp),
    ]
    .width(Fill)
    .height(EDGE);

    let mid = row![
        handle(West, EDGE.into(), Fill, Interaction::ResizingHorizontally),
        space().width(Fill).height(Fill),
        handle(East, EDGE.into(), Fill, Interaction::ResizingHorizontally),
    ]
    .width(Fill)
    .height(Fill);

    let bot = row![
        handle(SouthWest, CORNER.into(), EDGE.into(), Interaction::ResizingDiagonallyUp),
        handle(South, Fill, EDGE.into(), Interaction::ResizingVertically),
        handle(SouthEast, CORNER.into(), EDGE.into(), Interaction::ResizingDiagonallyDown),
    ]
    .width(Fill)
    .height(EDGE);

    stack![content, column![top, mid, bot].width(Fill).height(Fill)]
        .width(Fill)
        .height(Fill)
        .into()
}

impl App {
    fn subscription(&self) -> Subscription<Msg> {
        let dragging_split = self
            .windows
            .values()
            .any(|w| matches!(w, WindowKind::Popup(p) if p.dragging_split));
        if dragging_split {
            Subscription::batch([events(), split_drag_events()])
        } else {
            events()
        }
    }

    fn view(&self, id: window::Id) -> Element<'_, Msg> {
        let p = match self.windows.get(&id) {
            Some(WindowKind::Settings(s)) => {
                return resizable_frame(id, s.view(&self.cfg).map(move |e| Msg::Settings(id, e)));
            }
            Some(WindowKind::Popup(state)) => {
                return resizable_frame(
                    id,
                    state
                        .view(&self.cfg, self.cfg.general.font_size)
                        .map(move |e| Msg::Popup(id, e)),
                );
            }
            Some(WindowKind::Ocr(state)) => {
                return resizable_frame(
                    id,
                    state
                        .view(self.cfg.general.font_size)
                        .map(move |e| Msg::Ocr(id, e)),
                );
            }
            Some(WindowKind::Pane(p)) => p,
            None => return iced::widget::text("").into(),
        };
        let active_id = p
            .sheet
            .as_ref()
            .map(|sheet| sheet.doc.actual_source.as_str())
            .filter(|id| !id.is_empty())
            .or_else(|| self.cfg.translate_profiles.get(p.index).map(|v| v.id.as_str()))
            .unwrap_or("无");
        let engines = self
            .cfg
            .translate_profiles
            .iter()
            .map(|prof| {
                (
                    crate::popup::source_short_label(&prof.id).to_string(),
                    prof.id == active_id,
                )
            })
            .collect();
        if p.screen.is_none() {
            p.pin_view(
                &self.cfg.general.pin_shadow_color,
                self.cfg.general.pin_corner_radius,
                active_id,
                engines,
            )
        } else {
            p.view(active_id, engines)
        }
    }
    fn popup(&mut self, source: Option<String>) -> Task<Msg> {
        let pin_on_open = source.is_some();
        let existing = self.windows.iter().find_map(|(&id,w)|
            matches!(w, WindowKind::Popup(_)).then_some(id));
        let (id, open) = match existing {
            Some(id) if !pin_on_open && self.popup_focused => {
                self.windows.remove(&id);
                self.popup_focused = false;
                self.persist_window_sizes();
                return window::close(id);
            }
            Some(id) => {
                let mut pinned = pin_on_open;
                if let Some(WindowKind::Popup(state)) = self.windows.get_mut(&id) {
                    if pin_on_open {
                        state.pinned = true;
                    }
                    pinned = state.pinned;
                }
                (id, restore_window(id, pinned))
            }
            None => {
                let (id, task) = window::open(self.geometry.settings());
                let mut state = PopupState::new();
                state.pinned = pin_on_open;
                self.windows.insert(id, WindowKind::Popup(state));
                self.popup_focused = true;
                (id, task.discard().chain(restore_window(id, pin_on_open)))
            }
        };
        let query = source.map_or_else(Task::none, |s|
            self.update(Msg::Popup(id, popup::Event::Prefill(s))));
        Task::batch([open.chain(iced::widget::operation::focus("popup-input")), query])
    }

    fn has_overlay(&self) -> bool {
        self.windows
            .values()
            .any(|w| matches!(w, WindowKind::Pane(p) if p.screen.is_some()))
    }

    fn persist_window_sizes(&mut self) {
        let popup_sz = self.geometry.size.map(|s| [s.width.round(), s.height.round()]);
        let settings_sz = self.settings_size.map(|s| [s.width.round(), s.height.round()]);
        let ocr_sz = self.ocr_size.map(|s| [s.width.round(), s.height.round()]);
        if self.cfg.general.popup_size == popup_sz
            && self.cfg.general.settings_size == settings_sz
            && self.cfg.general.ocr_size == ocr_sz
        {
            return;
        }
        let mut next = (*self.cfg).clone();
        next.general.popup_size = popup_sz;
        next.general.settings_size = settings_sz;
        next.general.ocr_size = ocr_sz;
        if let Ok(path) = AppConfig::default_path() {
            let _ = next.save(path);
        }
        self.cfg = Arc::new(next);
    }

    fn close_window(&mut self, id: window::Id) -> Task<Msg> {
        let removed = self.windows.remove(&id);
        let was_overlay = matches!(removed, Some(WindowKind::Pane(ref p)) if p.screen.is_some());
        let was_popup = matches!(removed, Some(WindowKind::Popup(_)));
        if matches!(
            removed,
            Some(WindowKind::Popup(_) | WindowKind::Settings(_) | WindowKind::Ocr(_))
        ) {
            self.persist_window_sizes();
        }
        if let Some(WindowKind::Settings(s)) = removed
            && s.is_recording_hotkey()
        {
            #[cfg(windows)]
            if let Some(hm) = &mut self.hotkeys {
                let _ = hm.reload(&self.cfg.hotkeys);
            }
        }
        release_selector();
        let release = if was_overlay && !self.capturing && !self.has_overlay() {
            // Let Mutter finish processing the destroy/unmap before re-enabling animations
            // (matches Netflate/LumineCapture's close roundtrip ordering).
            schedule_release_anim(90)
        } else {
            Task::none()
        };
        let stop_tts = if was_popup {
            Task::future(scano_platform::tts::stop()).discard()
        } else {
            Task::none()
        };
        Task::batch([window::close(id), release, stop_tts])
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Command(ToggleTextPopup) => return self.popup(None),
            Msg::Popup(id, event) => {
                if let Some(WindowKind::Popup(state)) = self.windows.get_mut(&id) {
                    match event {
                        popup::Event::Move(pos) => {
                            if pos.x.is_finite()
                                && pos.y.is_finite()
                                && (-10000.0..=10000.0).contains(&pos.x)
                                && (-10000.0..=10000.0).contains(&pos.y)
                            {
                                self.geometry.position = Some(pos);
                            }
                        }
                        popup::Event::Blur => (),
                        popup::Event::Close =>
                            return self.update(Msg::Do(id, Close)),
                        popup::Event::DragWindow => return window::drag(id),
                        popup::Event::MinimizeWindow => return window::minimize(id, true),
                        popup::Event::MaximizeWindow => return window::toggle_maximize(id),
                        popup::Event::ShowWindowMenu => return window::show_system_menu(id),
                        popup::Event::CaptureTranslate =>
                            return self.update(Msg::Command(CaptureTranslate)),
                        popup::Event::CaptureOcr =>
                            return self.update(Msg::Command(CaptureOcr)),
                        popup::Event::OpenSettings =>
                            return self.update(Msg::Command(OpenSettings)),
                        popup::Event::Pin => {
                            state.pinned = !state.pinned;
                            let level = if state.pinned {
                                window::Level::AlwaysOnTop
                            } else {
                                window::Level::Normal
                            };
                            return window::set_level(id, level);
                        }
                        _ => return state.update(event, &self.cfg, &mut self.clipboard)
                            .map(move |e| Msg::Popup(id,e)),
                    }
                }
            }
            Msg::Command(Quit) => {
                self.persist_window_sizes();
                release_selector();
                #[cfg(windows)]
                {
                    self.win_overlay = None;
                }
                return Task::batch([
                    schedule_release_anim(0),
                    Task::future(scano_platform::tts::stop()).discard(),
                ])
                .chain(iced::exit())
            }
            Msg::Command(c @ (CaptureTranslate | CaptureOcr)) => {
                let ocr = c == CaptureOcr;
                // Auto-recover if a previous portal/capture call somehow stalled > 10s.
                if self.capturing
                    && self
                        .capturing_since
                        .is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(10))
                {
                    eprintln!("[scano] recovering from stalled capture state");
                    self.capturing = false;
                    self.capturing_since = None;
                }
                // Pre-warm local OCR worker during drag-selection to hide cold-start latency.
                pipeline::prewarm_local_ocr_async(self.cfg.clone());
                #[cfg(windows)]
                {
                    if !self.capturing && self.win_overlay.is_none() {
                        self.capturing = true;
                        self.capturing_since = Some(std::time::Instant::now());
                        let pin_hk = self.cfg.hotkeys.pin_overlay.clone();
                        return Task::perform(launch_win_overlay(ocr, pin_hk), move |r| {
                            Msg::WinOverlayStarted(ocr, r)
                        });
                    }
                }
                #[cfg(not(windows))]
                if !self.capturing &&
                        !self.windows.values().any(|w| matches!(w, WindowKind::Pane(p) if p.screen.is_some())) {
                    self.capturing = true;
                    self.capturing_since = Some(std::time::Instant::now());
                    return Task::perform(capture_and_select(), move |r| {
                        Msg::Captured(ocr, r)
                    })
                }
            }
            Msg::Command(OpenSettings) => {
                if let Some((&id,_)) = self.windows.iter().find(|(_,w)| matches!(w, WindowKind::Settings(_))) {
                    return window::minimize(id, false)
                        .chain(window::set_level(id, window::Level::AlwaysOnTop))
                        .chain(window::gain_focus(id))
                        .chain(window::set_level(id, window::Level::Normal));
                }
                let (id,open) = window::open(window::Settings {
                    #[cfg(target_os="linux")]
                    platform_specific: window::settings::PlatformSpecific {
                        application_id: "scano".into(),
                        ..Default::default()
                    },
                    size: self.settings_size.unwrap_or(iced::Size::new(900., 640.)),
                    min_size: Some(iced::Size::new(680., 460.)),
                    position: window::Position::Centered,
                    decorations: false,
                    transparent: theme::uses_custom_window_chrome(),
                    icon: app_window_icon(),
                    ..Default::default()
                });
                self.windows.insert(id,WindowKind::Settings(settings::SettingsState::new(&self.cfg)));
                let sync_auto = Task::perform(
                    async {
                        tokio::task::spawn_blocking(scano_platform::autostart::is_autostart_enabled)
                            .await
                            .ok()
                    },
                    move |res| res.map(|on| Msg::Settings(id, settings::Event::AutoSynced(on))),
                )
                .and_then(Task::done);
                return Task::batch([open.discard(), sync_auto])
            }
            Msg::Settings(id,event) => {
                match event {
                    settings::Event::DragWindow => return window::drag(id),
                    settings::Event::MinimizeWindow => return window::minimize(id, true),
                    settings::Event::MaximizeWindow => return window::toggle_maximize(id),
                    settings::Event::ShowWindowMenu => return window::show_system_menu(id),
                    settings::Event::CloseWindow => return self.close_window(id),
                    _ => {}
                }
                if let Some(WindowKind::Settings(s)) = self.windows.get_mut(&id) {
                    let was_rec = s.is_recording_hotkey();
                    let prev_proxy_mode = self.cfg.general.proxy_mode;
                    let prev_custom_proxy = self.cfg.general.custom_proxy.clone();
                    let task = s.update(event,&mut self.cfg,AppConfig::default_path());
                    if self.cfg.general.proxy_mode != prev_proxy_mode
                        || self.cfg.general.custom_proxy != prev_custom_proxy
                    {
                        scano_core::config::set_runtime_proxy(
                            self.cfg.general.proxy_mode,
                            &self.cfg.general.custom_proxy,
                        );
                        pipeline::reset_http_clients();
                    }
                    let now_rec = s.is_recording_hotkey();
                    let cleared = std::mem::take(&mut s.cleared);
                    let changed = std::mem::take(&mut s.hotkeys_changed);
                    #[cfg(windows)]
                    if let Some(hm) = &mut self.hotkeys {
                        if !was_rec && now_rec {
                            hm.pause();
                        } else if (was_rec && !now_rec) || changed {
                            let errs = hm.reload(&self.cfg.hotkeys);
                            if !errs.is_empty() {
                                s.set_status(format!("部分快捷键注册失败：{}", errs.join("；")));
                            }
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = (was_rec, now_rec, changed);
                    if cleared {
                        for w in self.windows.values_mut() {
                            if let WindowKind::Popup(p) = w { p.clear_history() }
                        }
                    }
                    return task.map(move |e| Msg::Settings(id,e))
                }
            }
            Msg::Key(id, key, physical, modifiers) => {
                if let Some(WindowKind::Settings(s)) = self.windows.get_mut(&id)
                    && s.is_recording_hotkey()
                {
                    s.record_hotkey(physical, modifiers, &mut self.cfg, AppConfig::default_path());
                    let done = !s.is_recording_hotkey();
                    let changed = std::mem::take(&mut s.hotkeys_changed);
                    #[cfg(windows)]
                    if (done || changed)
                        && let Some(hm) = &mut self.hotkeys
                    {
                        let errs = hm.reload(&self.cfg.hotkeys);
                        if !errs.is_empty() {
                            s.set_status(format!("部分快捷键注册失败：{}", errs.join("；")));
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = (done, changed);
                    return Task::none();
                }
                use keyboard::{Key, key::Named};
                let is_pane = matches!(self.windows.get(&id), Some(WindowKind::Pane(_)));
                let a = match key.as_ref() {
                    Key::Named(Named::Escape) => Close,
                    Key::Named(Named::Space) => Compare,
                    _ if is_pane
                        && matches_pin_hotkey(&self.cfg.hotkeys.pin_overlay, &key, modifiers) =>
                    {
                        Pin
                    }
                    Key::Character("c" | "C") if modifiers.control() => CopySelection,
                    _ => return Task::none(),
                };
                return self.update(Msg::Do(id, a));
            }
            Msg::OverlayReady => release_selector(),
            Msg::ResizeDrag(id, dir) => return window::drag_resize(id, dir),
            Msg::SplitCursor(id, x) => {
                if let Some(WindowKind::Popup(s)) = self.windows.get_mut(&id)
                    && s.dragging_split
                {
                    let win_w = self.geometry.size.map_or(980.0, |sz| sz.width);
                    let avail = (win_w - 58.0).max(200.0);
                    let ratio = (x - 29.0) / avail;
                    let _ = s.update(popup::Event::SplitMove(ratio), &self.cfg, &mut self.clipboard);
                }
            }
            Msg::SplitRelease(id) => {
                if let Some(WindowKind::Popup(s)) = self.windows.get_mut(&id)
                    && s.dragging_split
                {
                    s.dragging_split = false;
                }
            }
            Msg::Captured(ocr, result) => {
                self.capturing = false;
                self.capturing_since = None;
                match result {
                    Err(e) => {
                        eprintln!("截图失败 {e}");
                        return schedule_release_anim(90);
                    }
                    Ok(None) => {
                        return schedule_release_anim(90);
                    }
                    Ok(Some((img, scale, region))) => {
                        let (id, open) =
                            window::open(window::Settings {
                                    #[cfg(target_os="linux")]
                                    platform_specific: window::settings::PlatformSpecific {
                                        application_id: "scano".into(),
                                        ..Default::default()
                                    },
                                    // Avoid winit Fullscreen::Borderless on Windows so DWM does
                                    // not trigger MarkFullscreenWindow / DirectFlip transitions.
                                    #[cfg(windows)]
                                    fullscreen: false,
                                    #[cfg(windows)]
                                    resizable: false,
                                    #[cfg(windows)]
                                    size: iced::Size::new(
                                        (img.width() as f32 / scale).ceil(),
                                        (img.height() as f32 / scale).ceil(),
                                    ),
                                    #[cfg(windows)]
                                    position: window::Position::Specific(Point::ORIGIN),
                                    #[cfg(not(windows))]
                                    fullscreen: true,
                                    decorations: false,
                                    transparent: false,
                                    level: window::Level::AlwaysOnTop,
                                    ..Default::default()
                                });
                        let index =
                            self.cfg.translate_profiles.iter().position(|p|
                                        p.id == self.cfg.screenshot_default_id).unwrap_or(0);
                        let mut pane = Pane::new(id, img.clone(), ocr, index);
                        pane.scale_factor = scale;
                        let task = if let Some(region) = region {
                            pane.region = Some(region);
                            pane.loading = true;
                            let rx = pipeline::process_stream(
                                img,
                                region,
                                ocr,
                                self.cfg.clone(),
                                index,
                                true,
                            );
                            let stream = iced::futures::stream::unfold(rx, |mut rx| async move {
                                let ev = rx.recv().await?;
                                Some((ev, rx))
                            });
                            Task::run(stream, move |ev| match ev {
                                pipeline::StreamEvent::Partial(doc) => Msg::Partial(id, doc),
                                pipeline::StreamEvent::Done(r) => Msg::Done(id, r),
                            })
                        } else {
                            Task::none()
                        };
                        self.windows.insert(id, WindowKind::Pane(pane));
                        let open = open.then(|id| {
                            #[cfg(windows)]
                            let ready = Task::perform(
                                tokio::time::sleep(std::time::Duration::from_millis(32)),
                                |()| Msg::OverlayReady,
                            );
                            #[cfg(not(windows))]
                            let ready = Task::perform(
                                tokio::time::sleep(std::time::Duration::from_millis(120)),
                                |()| Msg::OverlayReady,
                            );
                            Task::batch([
                                window::scale_factor(id).map(move |f| Msg::Rescaled(id, f)),
                                ready,
                            ])
                        });
                        return Task::batch([open, task])
                    }
                }
            }
            Msg::Rescaled(id, factor) => {
                if let Some(WindowKind::Pane(p)) = self.windows.get_mut(&id) {
                    return p.set_scale_factor(factor);
                }
            }
            Msg::WindowResized(id, size) => {
                if size.width >= 300.0 && size.height >= 240.0 {
                    match self.windows.get(&id) {
                        Some(WindowKind::Popup(_)) => self.geometry.size = Some(size),
                        Some(WindowKind::Settings(_)) => self.settings_size = Some(size),
                        Some(WindowKind::Ocr(_)) => self.ocr_size = Some(size),
                        _ => {}
                    }
                }
            }
            Msg::WindowFocus(id, focused) => match self.windows.get_mut(&id) {
                Some(WindowKind::Pane(p)) => p.focused = focused,
                Some(WindowKind::Popup(_)) => {
                    self.popup_focused = focused;
                    if !focused {
                        let save_pos = window::position(id)
                            .and_then(move |pos| Task::done(Msg::Popup(id, popup::Event::Move(pos))));
                        return Task::batch([
                            save_pos,
                            self.update(Msg::Popup(id, popup::Event::Blur)),
                        ]);
                    }
                }
                _ => {}
            },
            Msg::Closed(id) => {
                let removed = self.windows.remove(&id);
                if matches!(
                    removed,
                    Some(WindowKind::Popup(_) | WindowKind::Settings(_) | WindowKind::Ocr(_))
                ) {
                    self.persist_window_sizes();
                }
                let was_overlay =
                    matches!(removed, Some(WindowKind::Pane(ref p)) if p.screen.is_some());
                if let Some(WindowKind::Settings(s)) = removed
                    && s.is_recording_hotkey()
                {
                    #[cfg(windows)]
                    if let Some(hm) = &mut self.hotkeys {
                        let _ = hm.reload(&self.cfg.hotkeys);
                    }
                }
                if was_overlay {
                    release_selector();
                }
                if was_overlay && !self.capturing && !self.has_overlay() {
                    return schedule_release_anim(90);
                }
            }
            #[cfg(windows)]
            Msg::WinOverlayStarted(ocr, result) => {
                self.capturing = false;
                self.capturing_since = None;
                match result {
                    Err(e) => eprintln!("截图启动失败 {e}"),
                    Ok(slot) => {
                        let launch = slot.0.lock().ok().and_then(|mut g| g.take());
                        if let Some(launch) = launch {
                            let index = self
                                .cfg
                                .translate_profiles
                                .iter()
                                .position(|p| p.id == self.cfg.screenshot_default_id)
                                .unwrap_or(0);
                            self.win_overlay = Some(WinOverlaySession {
                                host: launch.host,
                                image: launch.image,
                                origin_phys: launch.origin_phys,
                                scale_factor: launch.scale_factor,
                                region: None,
                                ocr,
                                index,
                                sheet: None,
                            });
                            let stream = iced::futures::stream::unfold(
                                launch.events,
                                |mut rx| async move {
                                    let ev = rx.recv().await?;
                                    Some((ev, rx))
                                },
                            );
                            return Task::run(stream, Msg::WinOverlayEvent);
                        }
                    }
                }
            }
            #[cfg(windows)]
            Msg::WinOverlayEvent(event) => {
                use scano_win::overlay_host::{OverlayAction, OverlayCommand, OverlayEvent};
                match event {
                    OverlayEvent::Closed => {
                        self.win_overlay = None;
                    }
                    OverlayEvent::Selected { region } => {
                        if let Some(sess) = &mut self.win_overlay {
                            sess.region = Some(region);
                            let img = sess.image.clone();
                            let ocr = sess.ocr;
                            let idx = sess.index;
                            let rx = pipeline::process_stream(
                                img,
                                region,
                                ocr,
                                self.cfg.clone(),
                                idx,
                                true,
                            );
                            let stream = iced::futures::stream::unfold(rx, |mut rx| async move {
                                let ev = rx.recv().await?;
                                Some((ev, rx))
                            });
                            return Task::run(stream, |ev| match ev {
                                pipeline::StreamEvent::Partial(doc) => Msg::WinOverlayPartial(doc),
                                pipeline::StreamEvent::Done(r) => Msg::WinOverlayDone(r),
                            });
                        }
                    }
                    OverlayEvent::Action(action) => match action {
                        OverlayAction::Close => {
                            self.win_overlay = None;
                        }
                        OverlayAction::ToggleCompare => {
                            if let Some(sess) = &mut self.win_overlay
                                && let Some(sheet) = &mut sess.sheet
                            {
                                sheet.toggle();
                            }
                        }
                        OverlayAction::Pin => {
                            if let Some(sess) = &self.win_overlay
                                && let Some(region) = sess.region
                                && let Some(sheet) = sess.sheet.clone()
                            {
                                let (pinned_pane, open) = Pane::open_pinned(
                                    region,
                                    Some(sheet),
                                    sess.index,
                                    sess.ocr,
                                    sess.scale_factor,
                                    sess.origin_phys,
                                );
                                let pid = pinned_pane.id;
                                self.windows.insert(pid, WindowKind::Pane(pinned_pane));
                                return open.then(move |_| {
                                    Task::batch([
                                        window::scale_factor(pid)
                                            .map(move |f| Msg::Rescaled(pid, f)),
                                        Task::perform(
                                            async {
                                                tokio::time::sleep(
                                                    std::time::Duration::from_millis(32),
                                                )
                                                .await;
                                            },
                                            |()| Msg::WinOverlayClose,
                                        ),
                                    ])
                                });
                            }
                        }
                        OverlayAction::ToPopup => {
                            let source = self
                                .win_overlay
                                .as_ref()
                                .and_then(|s| s.sheet.as_ref())
                                .and_then(|sh| sh.copy(CopySource));
                            self.win_overlay = None;
                            return self.popup(source);
                        }
                        OverlayAction::SwitchEngine | OverlayAction::SelectEngine(_) => {
                            if let Some(sess) = &mut self.win_overlay
                                && !self.cfg.translate_profiles.is_empty()
                            {
                                sess.index = match action {
                                    OverlayAction::SelectEngine(idx)
                                        if idx < self.cfg.translate_profiles.len() =>
                                    {
                                        idx
                                    }
                                    _ => (sess.index + 1) % self.cfg.translate_profiles.len(),
                                };
                                let next_label = crate::popup::source_short_label(
                                    self.cfg
                                        .translate_profiles
                                        .get(sess.index)
                                        .map(|p| p.id.as_str())
                                        .unwrap_or(""),
                                );
                                sess.host.send(OverlayCommand::SetLoading(format!(
                                    "切换至 {next_label}…"
                                )));
                                if let Some(sheet) = &sess.sheet {
                                    let doc = (*sheet.doc).clone();
                                    let idx = sess.index;
                                    return Task::perform(
                                        pipeline::translate(doc, self.cfg.clone(), idx),
                                        |r| Msg::WinOverlayDone(r.map_err(|e| e.to_string())),
                                    );
                                } else if let Some(region) = sess.region {
                                    let img = sess.image.clone();
                                    let ocr = sess.ocr;
                                    let idx = sess.index;
                                    return Task::perform(
                                        pipeline::process_with_race(
                                            img,
                                            region,
                                            ocr,
                                            self.cfg.clone(),
                                            idx,
                                            false,
                                        ),
                                        |r| Msg::WinOverlayDone(r.map_err(|e| e.to_string())),
                                    );
                                }
                            }
                        }
                        OverlayAction::CopyText => {
                            if let Some(sess) = &self.win_overlay
                                && let Some(sheet) = &sess.sheet
                                && let Some(text) = sheet.copy(CopyText)
                            {
                                if let Some(c) = &mut self.clipboard {
                                    if let Err(e) = c.set_text(text) {
                                        sess.host.send(OverlayCommand::SetStatus(format!("复制失败: {e}")));
                                    } else {
                                        sess.host.send(OverlayCommand::SetStatus("已复制译文".into()));
                                    }
                                }
                            }
                        }
                        OverlayAction::CopySource => {
                            if let Some(sess) = &self.win_overlay
                                && let Some(sheet) = &sess.sheet
                                && let Some(text) = sheet.copy(CopySource)
                            {
                                if let Some(c) = &mut self.clipboard {
                                    if let Err(e) = c.set_text(text) {
                                        sess.host.send(OverlayCommand::SetStatus(format!("复制失败: {e}")));
                                    } else {
                                        sess.host.send(OverlayCommand::SetStatus("已复制原文".into()));
                                    }
                                }
                            }
                        }
                        OverlayAction::CopyImage => {
                            if let Some(sess) = &self.win_overlay
                                && let Some(sheet) = &sess.sheet
                            {
                                if let Some(c) = &mut self.clipboard {
                                    if let Err(e) = c.set_image(&sheet.image()) {
                                        sess.host.send(OverlayCommand::SetStatus(format!("复制失败: {e}")));
                                    } else {
                                        sess.host.send(OverlayCommand::SetStatus("已复制图片".into()));
                                    }
                                }
                            }
                        }
                        OverlayAction::Save => {
                            if let Some(sess) = &self.win_overlay
                                && let Some(sheet) = &sess.sheet
                            {
                                let image = sheet.image();
                                let save_dir = self.cfg.general.pin_save_dir.clone();
                                return Task::perform(
                                    async move {
                                        tokio::task::spawn_blocking(move || pin::save(&image, &save_dir))
                                            .await
                                            .map_err(|e| e.to_string())?
                                            .map(|p| p.display().to_string())
                                    },
                                    Msg::WinOverlaySaved,
                                );
                            }
                        }
                    },
                }
            }
            #[cfg(windows)]
            Msg::WinOverlayDone(result) => {
                use scano_win::overlay_host::OverlayCommand;
                match result {
                    Ok(Output::Text(text)) => {
                        self.win_overlay = None;
                        let status = if text.is_empty() {
                            "未识别到文字".to_string()
                        } else if let Some(c) = &mut self.clipboard {
                            match c.set_text(text.clone()) {
                                Ok(()) => "已自动复制到剪贴板".to_string(),
                                Err(e) => format!("复制失败：{e}"),
                            }
                        } else {
                            "识别完成".to_string()
                        };
                        let (ocr_id, open) = window::open(window::Settings {
                            size: self.ocr_size.unwrap_or(iced::Size::new(560., 420.)),
                            min_size: Some(iced::Size::new(380., 280.)),
                            position: window::Position::Centered,
                            decorations: false,
                            transparent: false,
                            level: window::Level::AlwaysOnTop,
                            icon: app_window_icon(),
                            ..Default::default()
                        });
                        self.windows.insert(
                            ocr_id,
                            WindowKind::Ocr(ocr_popup::OcrState::new(&text, status)),
                        );
                        return open.discard();
                    }
                    Ok(Output::Image(doc)) => {
                        if let Some(sess) = &mut self.win_overlay {
                            let rendered = doc.session.rendered_image.clone();
                            let bgra = scano_win::color::rgba_to_bgra(rendered.as_raw());
                            let engine_label =
                                crate::popup::source_short_label(&doc.actual_source).to_string();
                            if let Some(actual_idx) = self
                                .cfg
                                .translate_profiles
                                .iter()
                                .position(|p| p.id == doc.actual_source)
                            {
                                sess.index = actual_idx;
                            }
                            let engines = self
                                .cfg
                                .translate_profiles
                                .iter()
                                .enumerate()
                                .map(|(i, p)| {
                                    (
                                        crate::popup::source_short_label(&p.id).to_string(),
                                        i == sess.index,
                                    )
                                })
                                .collect();
                            sess.sheet = Some(Sheet::new(doc));
                            sess.host.send(OverlayCommand::SetRendered {
                                bgra,
                                width: rendered.width(),
                                height: rendered.height(),
                                engine_label,
                                engines,
                            });
                        }
                    }
                    Err(e) => {
                        if let Some(sess) = &self.win_overlay {
                            sess.host.send(OverlayCommand::SetError(e));
                        }
                    }
                }
            }
            #[cfg(windows)]
            Msg::WinOverlayPartial(doc) => {
                use scano_win::overlay_host::OverlayCommand;
                if let Some(sess) = &mut self.win_overlay {
                    let rendered = doc.session.rendered_image.clone();
                    let bgra = scano_win::color::rgba_to_bgra(rendered.as_raw());
                    let engine_label =
                        crate::popup::source_short_label(&doc.actual_source).to_string();
                    let engines = self
                        .cfg
                        .translate_profiles
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            (
                                crate::popup::source_short_label(&p.id).to_string(),
                                i == sess.index,
                            )
                        })
                        .collect();
                    sess.sheet = Some(Sheet::new(doc));
                    sess.host.send(OverlayCommand::SetRendered {
                        bgra,
                        width: rendered.width(),
                        height: rendered.height(),
                        engine_label,
                        engines,
                    });
                }
            }
            #[cfg(windows)]
            Msg::WinOverlaySaved(res) => {
                if let Some(sess) = &self.win_overlay {
                    let msg = match res {
                        Ok(p) => format!("已保存: {p}"),
                        Err(e) => format!("保存失败: {e}"),
                    };
                    sess.host
                        .send(scano_win::overlay_host::OverlayCommand::SetStatus(msg));
                }
            }
            #[cfg(windows)]
            Msg::WinOverlayClose => {
                self.win_overlay = None;
            }
            Msg::Ocr(id, event) => {
                match event {
                    ocr_popup::Event::Edit(action) => {
                        if let Some(WindowKind::Ocr(st)) = self.windows.get_mut(&id) {
                            let edited = action.is_edit();
                            st.content.perform(action);
                            if edited {
                                st.status = "已修改（点击「复制」更新剪贴板）".into();
                            }
                        }
                    }
                    ocr_popup::Event::Copy => {
                        if let Some(WindowKind::Ocr(st)) = self.windows.get_mut(&id) {
                            let text = st.content.text();
                            st.status = match self
                                .clipboard
                                .as_mut()
                                .ok_or("剪贴板不可用".to_string())
                                .and_then(|c| c.set_text(text).map_err(|e| e.to_string()))
                            {
                                Ok(()) => "已复制到剪贴板".into(),
                                Err(e) => format!("复制失败：{e}"),
                            };
                        }
                    }
                    ocr_popup::Event::Translate => {
                        let text = if let Some(WindowKind::Ocr(st)) = self.windows.remove(&id) {
                            st.content.text()
                        } else {
                            return Task::none();
                        };
                        return Task::batch([window::close(id), self.popup(Some(text))]);
                    }
                    ocr_popup::Event::DragWindow => return window::drag(id),
                    ocr_popup::Event::MinimizeWindow => return window::minimize(id, true),
                    ocr_popup::Event::MaximizeWindow => return window::toggle_maximize(id),
                    ocr_popup::Event::ShowWindowMenu => return window::show_system_menu(id),
                    ocr_popup::Event::Close => {
                        self.windows.remove(&id);
                        return window::close(id);
                    }
                }
            }
            Msg::Partial(id, doc) => {
                if let Some(WindowKind::Pane(p)) = self.windows.get_mut(&id) {
                    if let Some(actual_idx) = self
                        .cfg
                        .translate_profiles
                        .iter()
                        .position(|prof| prof.id == doc.actual_source)
                    {
                        p.index = actual_idx;
                    }
                    p.sheet = Some(Sheet::new(doc));
                    if p.screen.is_none() {
                        p.refresh_scaled();
                    }
                }
            }
            Msg::Done(id, result) => {
                let Some(WindowKind::Pane(p)) =
                    self.windows.get_mut(&id) else { return Task::none() };
                p.loading = false;
                match result {
                    Ok(Output::Text(t)) => {
                        let status = match self
                            .clipboard
                            .as_mut()
                            .ok_or("剪贴板不可用".to_string())
                            .and_then(|c| c.set_text(t.clone()).map_err(|e| e.to_string()))
                        {
                            Ok(()) => "已自动复制到剪贴板，可直接编辑".into(),
                            Err(e) => format!("自动复制失败：{e}"),
                        };
                        let close_old = self.close_window(id);
                        let (ocr_id, open) = window::open(window::Settings {
                            #[cfg(target_os = "linux")]
                            platform_specific: window::settings::PlatformSpecific {
                                application_id: "scano".into(),
                                ..Default::default()
                            },
                            size: self.ocr_size.unwrap_or(iced::Size::new(560., 400.)),
                            min_size: Some(iced::Size::new(380., 260.)),
                            position: window::Position::Centered,
                            decorations: false,
                            transparent: theme::uses_custom_window_chrome(),
                            level: window::Level::AlwaysOnTop,
                            icon: app_window_icon(),
                            ..Default::default()
                        });
                        self.windows.insert(
                            ocr_id,
                            WindowKind::Ocr(ocr_popup::OcrState::new(&t, status)),
                        );
                        return Task::batch([
                            close_old,
                            open.discard()
                                .chain(iced::widget::operation::focus("ocr-output")),
                        ]);
                    }
                    Ok(Output::Image(doc)) => {
                        if let Some(actual_idx) = self
                            .cfg
                            .translate_profiles
                            .iter()
                            .position(|p| p.id == doc.actual_source)
                        {
                            p.index = actual_idx;
                        }
                        p.sheet = Some(Sheet::new(doc));
                        if p.screen.is_none() {
                            p.refresh_scaled();
                        }
                    }
                    Err(e) => { eprintln!("{e}"); p.error = Some(e) }
                }
            }
            Msg::Do(id, Close) => return self.close_window(id),
            Msg::Do(id, a) => {
                let Some(WindowKind::Pane(p)) =
                    self.windows.get_mut(&id) else { return Task::none() };
                let pinned = p.screen.is_none();
                match a {
                    RightClose if pinned => {
                        if let Some(sheet) = &mut p.sheet {
                            sheet.toggle();
                            sheet.prepare_scaled(p.zoom);
                        }
                    }
                    RightClose => return self.close_window(id),
                    Drag if pinned => return window::drag(id),
                    ClearSelection => {
                        p.clear_selection();
                        p.engine_menu_open = false;
                    }
                    Hover(h) if pinned => return p.set_hovered(h),
                    Zoom(d) if pinned => return p.zoom(d),
                    Select(region) if !p.loading && p.sheet.is_none() => {
                        if let Some((screen, _)) = &p.screen {
                            p.region = Some(region);
                            p.error = None;
                            p.loading = true;
                            let rx = pipeline::process_stream(
                                screen.clone(),
                                region,
                                p.ocr,
                                self.cfg.clone(),
                                p.index,
                                true,
                            );
                            let stream = iced::futures::stream::unfold(rx, |mut rx| async move {
                                let ev = rx.recv().await?;
                                Some((ev, rx))
                            });
                            return Task::run(stream, move |ev| match ev {
                                pipeline::StreamEvent::Partial(doc) => Msg::Partial(id, doc),
                                pipeline::StreamEvent::Done(r) => Msg::Done(id, r),
                            });
                        }
                    }
                    Down(_) | Move(_) | Up(_) => {
                        if p.pointer(a) && let Some((screen, _)) = &p.screen &&
                                let Some(region) = p.region {
                            p.loading = true;
                            let rx = pipeline::process_stream(
                                screen.clone(),
                                region,
                                p.ocr,
                                self.cfg.clone(),
                                p.index,
                                true,
                            );
                            let stream = iced::futures::stream::unfold(rx, |mut rx| async move {
                                let ev = rx.recv().await?;
                                Some((ev, rx))
                            });
                            return Task::run(stream, move |ev| match ev {
                                pipeline::StreamEvent::Partial(doc) => Msg::Partial(id, doc),
                                pipeline::StreamEvent::Done(r) => Msg::Done(id, r),
                            });
                        }
                    }
                    _ if p.loading => (),
                    ToggleEngineMenu => {
                        p.engine_menu_open = !p.engine_menu_open;
                    }
                    Switch | SelectEngine(_) if !self.cfg.translate_profiles.is_empty() => {
                        p.engine_menu_open = false;
                        p.index = match a {
                            SelectEngine(idx) if idx < self.cfg.translate_profiles.len() => idx,
                            _ => (p.index + 1) % self.cfg.translate_profiles.len(),
                        };
                        p.loading = true;
                        p.error = None;
                        if let Some(sheet) = &p.sheet {
                            return Task::perform(
                                pipeline::translate((*sheet.doc).clone(), self.cfg.clone(), p.index),
                                move |r| Msg::Done(id, r.map_err(|e| e.to_string())),
                            );
                        } else if let Some((img, _)) = &p.screen
                            && let Some(region) = p.region
                        {
                            return Task::perform(
                                pipeline::process_with_race(
                                    img.clone(),
                                    region,
                                    p.ocr,
                                    self.cfg.clone(),
                                    p.index,
                                    false,
                                ),
                                move |r| Msg::Done(id, r.map_err(|e| e.to_string())),
                            );
                        }
                    }
                    _ => {
                        let Some(sheet) = &mut p.sheet else { return Task::none() };
                        match a {
                            Compare => {
                                sheet.toggle();
                                if pinned {
                                    sheet.prepare_scaled(p.zoom);
                                }
                            }
                            ToPopup => {
                                let source = sheet.copy(CopySource);
                                if pinned {
                                    return self.popup(source);
                                }
                                return Task::batch([self.close_window(id), self.popup(source)])
                            }
                            Pin if !pinned => {
                                let (pinned_pane, open) = p.clone_for_pin();
                                let pid = pinned_pane.id;
                                self.windows.insert(pid, WindowKind::Pane(pinned_pane));
                                return open.then(move |_| {
                                    #[cfg(windows)]
                                    let close_old = Task::perform(
                                        async {
                                            tokio::time::sleep(std::time::Duration::from_millis(32))
                                                .await;
                                        },
                                        move |()| Msg::Do(id, Close),
                                    );
                                    #[cfg(not(windows))]
                                    let close_old = Task::done(Msg::Do(id, Close));
                                    Task::batch([
                                        window::scale_factor(pid)
                                            .map(move |f| Msg::Rescaled(pid, f)),
                                        close_old,
                                    ])
                                });
                            }
                            CopyImage | CopySelection | CopySource | CopyText => {
                                if let Some(c) = &mut self.clipboard {
                                    let result =
                                        if matches!(a,CopyImage) {
                                            c.set_image(&sheet.image())
                                        } else if let Some(text) = sheet.copy(a) {
                                            c.set_text(text)
                                        } else { return Task::none() };
                                    if let Err(e) = result { eprintln!("{e}") }
                                } else { eprintln!("剪贴板不可用") }
                            }
                            Save => {
                                let image = sheet.image();
                                let save_dir = self.cfg.general.pin_save_dir.clone();
                                return Task::future(async move
                                                {
                                                match tokio::task::spawn_blocking(move ||
                                                                pin::save(&image, &save_dir)).await {
                                                    Ok(Ok(path)) => eprintln!("已保存 {}",path.display()),
                                                    result => eprintln!("保存失败 {result:?}"),
                                                }
                                            }).discard()
                            }
                            _ => (),
                        }
                    }
                }
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands() {
        #[cfg(windows)]
        assert_eq!(parse(&[]), Ok(Some(ToggleTextPopup)));
        #[cfg(not(windows))]
        assert_eq!(parse(&[]), Ok(None));
        assert_eq!(parse(&["daemon".into()]),Ok(None));
        for (s, c) in
            [("capture", CaptureTranslate), ("ocr", CaptureOcr),
                    ("translate", ToggleTextPopup), ("settings", OpenSettings),
                    ("quit", Quit)] {
            assert_eq!(parse(&[s.into()]),Ok(Some(c)))
        }
    }
    #[test]
    fn invalid() {
        assert!(parse(&["bad".into()]).is_err());
        assert!(parse(&["capture".into(),"quit".into()]).is_err())
    }
}
