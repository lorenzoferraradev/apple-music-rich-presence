use std::borrow::Cow;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use reqwest::blocking::Client;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon as WindowIcon, Window, WindowBuilder};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWCP_ROUND,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::MARGINS;
use wry::http::{header::CONTENT_TYPE, Response, StatusCode};
use wry::{WebContext, WebViewBuilder};

use crate::instance::SingleInstanceGuard;
use crate::itunes::upgrade_artwork_url;
use crate::tray::generate_icon_rgba;
use crate::ui_bridge::{UiAction, UiBridgeClient};

const COVER_DOWNLOAD_SIZE_PX: u32 = 3000;

const INDEX_HTML: &[u8] = include_bytes!("../../ui/dist/index.html");
const APP_JS: &[u8] = include_bytes!("../../ui/dist/assets/app.js");
const APP_CSS: &[u8] = include_bytes!("../../ui/dist/assets/app.css");

#[derive(Debug, Clone, PartialEq, Eq)]
enum WindowControl {
    Drag,
    Minimize,
    Close,
    DownloadCover {
        url: String,
        title: String,
        artist: String,
    },
}

enum GuiEvent {
    BridgeResponse(String),
    GuiNotice { message: String, is_error: bool },
    WindowControl(WindowControl),
}

/// Runs the on-demand WebView2 dashboard in its own `--gui` subprocess.
///
/// Closing the window exits this process completely so Windows releases 100% of WebView2 RAM.
pub fn run_gui() -> Result<(), String> {
    let _gui_guard = match SingleInstanceGuard::acquire_gui()? {
        Some(guard) => guard,
        None => return Ok(()),
    };

    let client = UiBridgeClient::from_env()?;
    let (req_tx, req_rx) = mpsc::channel::<String>();

    let event_loop = EventLoopBuilder::<GuiEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    thread::spawn(move || {
        while let Ok(raw_req) = req_rx.recv() {
            let response_json = match serde_json::from_str::<UiAction>(&raw_req) {
                Ok(action) => match client.request(action) {
                    Ok(resp) => serde_json::to_string(&resp)
                        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialize failed","snapshot":null}"#.to_string()),
                    Err(err) => serde_json::json!({
                        "ok": false,
                        "error": err,
                        "snapshot": null
                    })
                    .to_string(),
                },
                Err(err) => serde_json::json!({
                    "ok": false,
                    "error": format!("invalid ui action: {err}"),
                    "snapshot": null
                })
                .to_string(),
            };
            let _ = proxy.send_event(GuiEvent::BridgeResponse(response_json));
        }
    });

    let (rgba, width, height) = generate_icon_rgba();
    let window_icon = WindowIcon::from_rgba(rgba, width, height)
        .map_err(|err| format!("failed to build window icon: {err}"))?;

    let window = WindowBuilder::new()
        .with_title("Apple Music Rich Presence")
        .with_inner_size(LogicalSize::new(904.0, 392.0))
        .with_decorations(false)
        .with_resizable(false)
        .with_maximizable(false)
        .with_undecorated_shadow(true)
        .with_window_icon(Some(window_icon))
        .build(&event_loop)
        .map_err(|err| format!("failed to create dashboard window: {err}"))?;

    apply_win32_frameless_chrome(&window);

    let web_context = Box::leak(Box::new(WebContext::new(Some(webview2_data_dir()))));
    let ipc_proxy = event_loop.create_proxy();
    let notice_proxy = event_loop.create_proxy();

    let webview = WebViewBuilder::new_with_web_context(web_context)
        .with_custom_protocol("amrp".into(), |_webview_id, request| {
            serve_asset(request.uri().path())
        })
        .with_url("http://amrp.localhost/")
        .with_ipc_handler(move |request| {
            let body = request.body();
            if let Some(ctrl) = parse_window_control(body) {
                let _ = ipc_proxy.send_event(GuiEvent::WindowControl(ctrl));
            } else {
                let _ = req_tx.send(body.clone());
            }
        })
        .build(&window)
        .map_err(|err| format!("failed to initialize WebView2: {err}"))?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(GuiEvent::BridgeResponse(json)) => {
                let script = format!("window.__onBridgeResponse({json});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(GuiEvent::GuiNotice { message, is_error }) => {
                let payload = serde_json::json!({
                    "message": message,
                    "isError": is_error,
                })
                .to_string();
                let script = format!("window.__onGuiNotice({payload});");
                let _ = webview.evaluate_script(&script);
            }
            Event::UserEvent(GuiEvent::WindowControl(ctrl)) => match ctrl {
                WindowControl::Drag => {
                    let _ = window.drag_window();
                }
                WindowControl::Minimize => {
                    window.set_minimized(true);
                }
                WindowControl::Close => {
                    *control_flow = ControlFlow::Exit;
                }
                WindowControl::DownloadCover { url, title, artist } => {
                    spawn_download_cover(window.hwnd(), url, title, artist, notice_proxy.clone());
                }
            },
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

fn apply_win32_frameless_chrome(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut core::ffi::c_void);
    let corner_pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let margins = MARGINS {
        cxLeftWidth: 1,
        cxRightWidth: 1,
        cyTopHeight: 1,
        cyBottomHeight: 1,
    };

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const DWM_WINDOW_CORNER_PREFERENCE as *const core::ffi::c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

fn parse_window_control(raw: &str) -> Option<WindowControl> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let action = value.get("action")?.as_str()?;
    match action {
        "window_drag" => Some(WindowControl::Drag),
        "window_minimize" => Some(WindowControl::Minimize),
        "window_close" => Some(WindowControl::Close),
        "window_download_cover" => {
            let url = value.get("url")?.as_str()?.trim().to_string();
            if url.is_empty() {
                return None;
            }
            let title = value
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let artist = value
                .get("artist")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            Some(WindowControl::DownloadCover { url, title, artist })
        }
        _ => None,
    }
}

fn spawn_download_cover(
    hwnd_raw: isize,
    url: String,
    title: String,
    artist: String,
    proxy: EventLoopProxy<GuiEvent>,
) {
    thread::spawn(move || {
        if !url.starts_with("https://") {
            let _ = proxy.send_event(GuiEvent::GuiNotice {
                message: "Only HTTPS cover URLs can be downloaded".to_string(),
                is_error: true,
            });
            return;
        }

        let default_name = sanitize_cover_filename(&artist, &title);
        let dest_path = match prompt_save_cover_path(hwnd_raw, &default_name) {
            Some(path) => path,
            None => return,
        };

        let result = (|| -> Result<(), String> {
            let client = Client::builder()
                .timeout(Duration::from_secs(15))
                .user_agent(concat!(
                    "apple-music-rich-presence/",
                    env!("CARGO_PKG_VERSION")
                ))
                .build()
                .map_err(|err| format!("failed to build HTTP client: {err}"))?;

            let bytes = fetch_cover_bytes(&client, &url)?;

            fs::write(&dest_path, &bytes)
                .map_err(|err| format!("failed to save file: {err}"))?;
            Ok(())
        })();

        match result {
            Ok(()) => {
                let file_name = dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("cover.jpg");
                let _ = proxy.send_event(GuiEvent::GuiNotice {
                    message: format!("Cover saved to {file_name}"),
                    is_error: false,
                });
            }
            Err(err) => {
                let _ = proxy.send_event(GuiEvent::GuiNotice {
                    message: err,
                    is_error: true,
                });
            }
        }
    });
}

fn high_res_cover_url(url: &str) -> String {
    upgrade_artwork_url(url, COVER_DOWNLOAD_SIZE_PX)
}

fn fetch_cover_bytes(client: &Client, original_url: &str) -> Result<Vec<u8>, String> {
    let hi_res_url = high_res_cover_url(original_url);

    let download = |target: &str| -> Result<Vec<u8>, String> {
        let bytes = client
            .get(target)
            .send()
            .map_err(|err| format!("download failed: {err}"))?
            .error_for_status()
            .map_err(|err| format!("download failed: {err}"))?
            .bytes()
            .map_err(|err| format!("failed to read cover image: {err}"))?;
        Ok(bytes.to_vec())
    };

    if hi_res_url != original_url {
        match download(&hi_res_url) {
            Ok(bytes) => return Ok(bytes),
            Err(_) => return download(original_url),
        }
    }

    download(original_url)
}

fn sanitize_cover_filename(artist: &str, title: &str) -> String {
    let raw = match (artist.trim(), title.trim()) {
        ("", "") => "album-cover".to_string(),
        (a, "") => a.to_string(),
        ("", t) => t.to_string(),
        (a, t) => format!("{a} - {t}"),
    };

    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => ' ',
            other => other,
        })
        .collect();

    let trimmed = cleaned.trim().trim_matches('.').trim();
    let stem = if trimmed.is_empty() {
        "album-cover"
    } else {
        trimmed
    };

    format!("{stem}.jpg")
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn prompt_save_cover_path(hwnd_raw: isize, default_filename: &str) -> Option<PathBuf> {
    const MAX_BUF: usize = 4096;
    let mut file_buf = vec![0u16; MAX_BUF];
    let initial: Vec<u16> = default_filename.encode_utf16().collect();
    let copy_len = initial.len().min(MAX_BUF - 1);
    file_buf[..copy_len].copy_from_slice(&initial[..copy_len]);

    let filter = to_wide_null("JPEG Image (*.jpg)\0*.jpg\0All Files (*.*)\0*.*\0");
    let def_ext = to_wide_null("jpg");
    let title = to_wide_null("Save Album Cover");

    let initial_dir_wide = env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .filter(|p| p.is_dir())
        .and_then(|p| p.to_str().map(to_wide_null));

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(hwnd_raw as *mut core::ffi::c_void),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: MAX_BUF as u32,
        lpstrInitialDir: initial_dir_wide
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null()),
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        ..Default::default()
    };

    let accepted = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
    if !accepted {
        return None;
    }

    let nul_pos = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    let path_str = String::from_utf16_lossy(&file_buf[..nul_pos]);
    if path_str.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(path_str))
    }
}

fn serve_asset(path: &str) -> Response<Cow<'static, [u8]>> {
    let (status, content_type, body): (StatusCode, &str, &'static [u8]) = match path {
        "/" | "" | "/index.html" => (StatusCode::OK, "text/html; charset=utf-8", INDEX_HTML),
        "/assets/app.js" => (
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            APP_JS,
        ),
        "/assets/app.css" => (StatusCode::OK, "text/css; charset=utf-8", APP_CSS),
        _ => (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            b"Not Found",
        ),
    };

    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, content_type)
        .body(Cow::Borrowed(body))
        .unwrap_or_else(|_| {
            Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Cow::Borrowed(&b"Internal Server Error"[..]))
                .expect("fallback response must be valid")
        })
}

fn webview2_data_dir() -> PathBuf {
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        PathBuf::from(local_app_data)
            .join("apple-music-rich-presence")
            .join("webview2")
    } else {
        PathBuf::from(".cache").join("webview2")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serve_asset_returns_embedded_bundle_and_404_for_unknown() {
        let index = serve_asset("/");
        assert_eq!(index.status(), StatusCode::OK);
        assert_eq!(
            index.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        assert!(!index.body().is_empty());

        let js = serve_asset("/assets/app.js");
        assert_eq!(js.status(), StatusCode::OK);
        assert_eq!(
            js.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some("application/javascript; charset=utf-8")
        );
        assert!(!js.body().is_empty());

        let css = serve_asset("/assets/app.css");
        assert_eq!(css.status(), StatusCode::OK);
        assert_eq!(
            css.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some("text/css; charset=utf-8")
        );
        assert!(!css.body().is_empty());

        let missing = serve_asset("/missing");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn parse_window_control_handles_chrome_actions_only() {
        assert_eq!(
            parse_window_control(r#"{"action":"window_drag"}"#),
            Some(WindowControl::Drag)
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_minimize"}"#),
            Some(WindowControl::Minimize)
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_close"}"#),
            Some(WindowControl::Close)
        );
        assert_eq!(
            parse_window_control(
                r#"{"action":"window_download_cover","url":"https://is1-ssl.mzstatic.com/cover.jpg","title":"Song","artist":"Artist"}"#
            ),
            Some(WindowControl::DownloadCover {
                url: "https://is1-ssl.mzstatic.com/cover.jpg".to_string(),
                title: "Song".to_string(),
                artist: "Artist".to_string(),
            })
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_download_cover","url":"   "}"#),
            None
        );
        assert_eq!(parse_window_control(r#"{"action":"get_state"}"#), None);
        assert_eq!(parse_window_control("not json"), None);
    }

    #[test]
    fn sanitize_cover_filename_strips_invalid_windows_chars() {
        assert_eq!(
            sanitize_cover_filename("AC/DC", "Back: In *Black*?"),
            "AC_DC - Back_ In _Black__.jpg"
        );
        assert_eq!(sanitize_cover_filename("", ""), "album-cover.jpg");
        assert_eq!(sanitize_cover_filename("Daft Punk", ""), "Daft Punk.jpg");
    }

    #[test]
    fn high_res_cover_url_upgrades_600px_to_3000px_and_leaves_others_unchanged() {
        assert_eq!(
            high_res_cover_url("https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/aa/bb/cover.jpg/600x600bb.jpg"),
            "https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/aa/bb/cover.jpg/3000x3000bb.jpg"
        );
        assert_eq!(
            high_res_cover_url("https://example.com/custom-cover.jpg"),
            "https://example.com/custom-cover.jpg"
        );
    }
}
