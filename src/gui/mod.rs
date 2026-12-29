use std::borrow::Cow;
use std::env;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon as WindowIcon, ResizeDirection, Window, WindowBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWCP_ROUND,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::Controls::MARGINS;
use wry::http::{header::CONTENT_TYPE, Response, StatusCode};
use wry::{WebContext, WebViewBuilder};

use crate::instance::SingleInstanceGuard;
use crate::tray::generate_icon_rgba;
use crate::ui_bridge::{UiAction, UiBridgeClient};

const INDEX_HTML: &[u8] = include_bytes!("../../ui/dist/index.html");
const APP_JS: &[u8] = include_bytes!("../../ui/dist/assets/app.js");
const APP_CSS: &[u8] = include_bytes!("../../ui/dist/assets/app.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowControl {
    Drag,
    Minimize,
    Close,
    Resize(ResizeDirection),
}

enum GuiEvent {
    BridgeResponse(String),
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
        .with_inner_size(LogicalSize::new(920.0, 620.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .with_decorations(false)
        .with_resizable(true)
        .with_maximizable(false)
        .with_undecorated_shadow(true)
        .with_window_icon(Some(window_icon))
        .build(&event_loop)
        .map_err(|err| format!("failed to create dashboard window: {err}"))?;

    apply_win32_frameless_chrome(&window);

    let web_context = Box::leak(Box::new(WebContext::new(Some(webview2_data_dir()))));
    let ipc_proxy = event_loop.create_proxy();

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
                WindowControl::Resize(dir) => {
                    let _ = window.drag_resize_window(dir);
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
        "window_resize" => {
            let dir = match value.get("direction")?.as_str()? {
                "n" => ResizeDirection::North,
                "s" => ResizeDirection::South,
                "e" => ResizeDirection::East,
                "w" => ResizeDirection::West,
                "ne" => ResizeDirection::NorthEast,
                "nw" => ResizeDirection::NorthWest,
                "se" => ResizeDirection::SouthEast,
                "sw" => ResizeDirection::SouthWest,
                _ => return None,
            };
            Some(WindowControl::Resize(dir))
        }
        _ => None,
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
            parse_window_control(r#"{"action":"window_resize","direction":"n"}"#),
            Some(WindowControl::Resize(ResizeDirection::North))
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_resize","direction":"ne"}"#),
            Some(WindowControl::Resize(ResizeDirection::NorthEast))
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_resize","direction":"sw"}"#),
            Some(WindowControl::Resize(ResizeDirection::SouthWest))
        );
        assert_eq!(
            parse_window_control(r#"{"action":"window_resize","direction":"invalid"}"#),
            None
        );
        assert_eq!(parse_window_control(r#"{"action":"get_state"}"#), None);
        assert_eq!(parse_window_control("not json"), None);
    }
}
