use std::env;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon as WindowIcon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

use crate::instance::SingleInstanceGuard;
use crate::tray::generate_icon_rgba;
use crate::ui_bridge::{UiAction, UiBridgeClient};

enum GuiEvent {
    BridgeResponse(String),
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
        .with_inner_size(LogicalSize::new(860.0, 580.0))
        .with_min_inner_size(LogicalSize::new(720.0, 500.0))
        .with_window_icon(Some(window_icon))
        .build(&event_loop)
        .map_err(|err| format!("failed to create dashboard window: {err}"))?;

    let web_context = Box::leak(Box::new(WebContext::new(Some(webview2_data_dir()))));
    let html = build_html();

    let webview = WebViewBuilder::new_with_web_context(web_context)
        .with_html(html)
        .with_ipc_handler(move |request| {
            let _ = req_tx.send(request.body().clone());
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

fn build_html() -> String {
    const HTML_TEMPLATE: &str = include_str!("index.html");
    const STYLE_CSS: &str = include_str!("style.css");
    const APP_JS: &str = include_str!("app.js");

    HTML_TEMPLATE
        .replace("/*__STYLE__*/", STYLE_CSS)
        .replace("/*__SCRIPT__*/", APP_JS)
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
