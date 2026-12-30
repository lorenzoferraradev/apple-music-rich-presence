use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostQuitMessage,
    PostThreadMessageW, TranslateMessage, WM_APP, WM_USER,
};

use crate::autostart;
use crate::config::{DisplayStyle, ThemeMode};
use crate::ui_bridge::{GUI_PORT_ENV, GUI_TOKEN_ENV};

const WM_TRAY_STATUS_UPDATE: u32 = WM_APP + 1;
const WM_TRAY_MENU_EVENT: u32 = WM_APP + 2;
const WM_TRAY_ICON_EVENT: u32 = WM_APP + 3;
const MAX_TOOLTIP_CHARS: usize = 120;

/// Commands sent from the System Tray or GUI bridge to the background worker thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerCommand {
    SetEnabled(bool),
    SetTheme(ThemeMode),
    SetDisplayStyle(DisplayStyle),
    SetShowButton(bool),
    SetDebounceSecs(u64),
    SetDiscordAppId(Option<String>),
    ClearCache,
    ClearLogs,
    Shutdown,
}

/// Snapshot sent from the background worker to refresh System Tray text, checks, and tooltip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatusUpdate {
    pub track_label: String,
    pub discord_label: String,
    pub tooltip: String,
    pub rpc_enabled: bool,
    pub autostart_enabled: bool,
}

/// Thread-safe handle used by the worker to wake the Win32 message loop and refresh the tray.
#[derive(Clone)]
pub struct TrayNotifier {
    tx: Sender<TrayStatusUpdate>,
    main_thread_id: u32,
}

impl TrayNotifier {
    pub fn send(&self, update: TrayStatusUpdate) {
        if self.tx.send(update).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(
                    self.main_thread_id,
                    WM_TRAY_STATUS_UPDATE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

/// Runs the Windows System Tray icon and Win32 message loop on the calling thread.
pub fn run_tray<F>(
    cache_dir: PathBuf,
    gui_endpoint: (u16, String),
    initial_rpc_enabled: bool,
    cmd_tx: Sender<WorkerCommand>,
    cmd_rx: Receiver<WorkerCommand>,
    start_worker: F,
) -> Result<(), String>
where
    F: FnOnce(Receiver<WorkerCommand>, TrayNotifier) -> JoinHandle<()>,
{
    let main_thread_id = unsafe { GetCurrentThreadId() };

    // Ensure the thread message queue exists before the worker posts any messages.
    let mut init_msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut init_msg, None, WM_USER, WM_USER, PM_NOREMOVE);
    }

    let (status_tx, status_rx) = mpsc::channel::<TrayStatusUpdate>();
    let (menu_tx, menu_rx) = mpsc::channel::<MenuEvent>();
    let (icon_tx, icon_rx) = mpsc::channel::<TrayIconEvent>();

    let menu_thread_id = main_thread_id;
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if menu_tx.send(event).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(
                    menu_thread_id,
                    WM_TRAY_MENU_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    })));

    let icon_thread_id = main_thread_id;
    TrayIconEvent::set_event_handler(Some(move |event| {
        if icon_tx.send(event).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(
                    icon_thread_id,
                    WM_TRAY_ICON_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }));

    let menu = Menu::new();
    let open_gui_item = MenuItem::new("Open Dashboard", true, None);
    let track_item = MenuItem::new("Now playing: Idle", false, None);
    let discord_item = MenuItem::new("Discord: Connecting...", false, None);
    let toggle_rpc_item =
        CheckMenuItem::new("Enable Rich Presence", true, initial_rpc_enabled, None);
    let autostart_item =
        CheckMenuItem::new("Start with Windows", true, autostart::is_enabled(), None);
    let open_cache_item = MenuItem::new("Open Cache Folder", true, None);
    let clear_cache_item = MenuItem::new("Clear Metadata Cache", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    menu.append(&open_gui_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&track_item).map_err(|e| e.to_string())?;
    menu.append(&discord_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&toggle_rpc_item).map_err(|e| e.to_string())?;
    menu.append(&autostart_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&open_cache_item).map_err(|e| e.to_string())?;
    menu.append(&clear_cache_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&quit_item).map_err(|e| e.to_string())?;

    let (rgba, width, height) = generate_icon_rgba();
    let icon = Icon::from_rgba(rgba, width, height)
        .map_err(|err| format!("failed to build tray icon: {err}"))?;

    let tray_icon = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(format_tooltip("Idle", initial_rpc_enabled))
        .with_menu(Box::new(menu))
        .build()
        .map_err(|err| format!("failed to create tray icon: {err}"))?;
    tray_icon.set_show_menu_on_left_click(false);

    let notifier = TrayNotifier {
        tx: status_tx,
        main_thread_id,
    };
    let worker_handle = start_worker(cmd_rx, notifier);
    let (gui_port, gui_token) = gui_endpoint;

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_TRAY_STATUS_UPDATE => {
                while let Ok(update) = status_rx.try_recv() {
                    track_item.set_text(&update.track_label);
                    discord_item.set_text(&update.discord_label);
                    toggle_rpc_item.set_checked(update.rpc_enabled);
                    autostart_item.set_checked(update.autostart_enabled);
                    let _ = tray_icon.set_tooltip(Some(&update.tooltip));
                }
            }
            WM_TRAY_MENU_EVENT => {
                while let Ok(event) = menu_rx.try_recv() {
                    if event.id == open_gui_item.id() {
                        spawn_gui_process(gui_port, &gui_token);
                    } else if event.id == toggle_rpc_item.id() {
                        let enabled = toggle_rpc_item.is_checked();
                        let _ = cmd_tx.send(WorkerCommand::SetEnabled(enabled));
                    } else if event.id == autostart_item.id() {
                        let enabled = autostart_item.is_checked();
                        if let Err(err) = autostart::set_enabled(enabled) {
                            eprintln!("Failed to update Windows auto-start: {err}");
                            autostart_item.set_checked(!enabled);
                        }
                    } else if event.id == open_cache_item.id() {
                        open_folder_in_explorer(&cache_dir);
                    } else if event.id == clear_cache_item.id() {
                        let _ = cmd_tx.send(WorkerCommand::ClearCache);
                    } else if event.id == quit_item.id() {
                        let _ = cmd_tx.send(WorkerCommand::Shutdown);
                        unsafe {
                            PostQuitMessage(0);
                        }
                    }
                }
            }
            WM_TRAY_ICON_EVENT => {
                while let Ok(event) = icon_rx.try_recv() {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        spawn_gui_process(gui_port, &gui_token);
                    }
                }
            }
            _ => unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }

    drop(tray_icon);
    MenuEvent::set_event_handler(None);
    TrayIconEvent::set_event_handler::<fn(TrayIconEvent)>(None);
    let _ = cmd_tx.send(WorkerCommand::Shutdown);
    let _ = worker_handle.join();
    Ok(())
}

fn spawn_gui_process(port: u16, token: &str) {
    let Ok(exe) = env::current_exe() else {
        eprintln!("Failed to locate executable to launch dashboard.");
        return;
    };

    if let Err(err) = Command::new(exe)
        .arg("--gui")
        .env(GUI_PORT_ENV, port.to_string())
        .env(GUI_TOKEN_ENV, token)
        .spawn()
    {
        eprintln!("Failed to launch dashboard subprocess: {err}");
    }
}

/// Builds a concise tooltip strictly within Windows' 127-character tray limit.
pub fn format_tooltip(track_label: &str, enabled: bool) -> String {
    let raw = if enabled {
        format!("Apple Music RPC — {track_label}")
    } else {
        "Apple Music RPC — Paused (disabled)".to_string()
    };

    if raw.chars().count() <= MAX_TOOLTIP_CHARS {
        raw
    } else {
        let mut truncated: String = raw.chars().take(MAX_TOOLTIP_CHARS - 3).collect();
        truncated.push_str("...");
        truncated
    }
}

fn open_folder_in_explorer(dir: &Path) {
    if !dir.exists() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = Command::new("explorer.exe").arg(dir).spawn();
}

/// Generates a 32x32 RGBA Apple Music-inspired icon (rounded red gradient + white note).
pub fn generate_icon_rgba() -> (Vec<u8>, u32, u32) {
    const SIZE: usize = 32;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let half = 14.5_f32;
            let radius = 7.0_f32;
            let cx = (fx - 16.0).abs() - (half - radius);
            let cy = (fy - 16.0).abs() - (half - radius);
            let dist = (cx.max(0.0).powi(2) + cy.max(0.0).powi(2)).sqrt()
                + cx.max(cy).min(0.0)
                - radius;

            if dist > 0.5 {
                continue;
            }

            let alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
            let t = fy / SIZE as f32;
            let mut r = lerp(251.0, 250.0, t);
            let mut g = lerp(92.0, 35.0, t);
            let mut b = lerp(116.0, 59.0, t);

            let in_left_head = ((fx - 11.2) / 3.2).powi(2) + ((fy - 22.0) / 2.4).powi(2) <= 1.0;
            let in_right_head = ((fx - 20.5) / 3.2).powi(2) + ((fy - 20.2) / 2.4).powi(2) <= 1.0;
            let in_left_stem = (12.6..=14.6).contains(&fx) && (9.5..=22.0).contains(&fy);
            let in_right_stem = (21.9..=23.9).contains(&fx) && (7.8..=20.2).contains(&fy);
            let beam_y = 9.5 - (fx - 12.6) * (1.7 / 11.3);
            let in_beam = (12.6..=23.9).contains(&fx) && (beam_y..=beam_y + 3.2).contains(&fy);

            if in_left_head || in_right_head || in_left_stem || in_right_stem || in_beam {
                r = 255.0;
                g = 255.0;
                b = 255.0;
            }

            pixels[idx] = r as u8;
            pixels[idx + 1] = g as u8;
            pixels[idx + 2] = b as u8;
            pixels[idx + 3] = alpha;
        }
    }

    (pixels, SIZE as u32, SIZE as u32)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_32x32_rgba_icon() {
        let (rgba, width, height) = generate_icon_rgba();
        assert_eq!(width, 32);
        assert_eq!(height, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba[(16 * 32 + 16) * 4 + 3] > 200);
        assert_eq!(rgba[3], 0);
    }

    #[test]
    fn formats_tooltip_within_windows_limit() {
        assert_eq!(format_tooltip("Idle", true), "Apple Music RPC — Idle");
        assert_eq!(
            format_tooltip("Song", false),
            "Apple Music RPC — Paused (disabled)"
        );

        let long_title = "a".repeat(200);
        let tooltip = format_tooltip(&long_title, true);
        assert_eq!(tooltip.chars().count(), MAX_TOOLTIP_CHARS);
        assert!(tooltip.ends_with("..."));
    }
}
