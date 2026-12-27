//! The window's process (`--window`), drawn with GPUI. It owns no data: it asks the engine that started it.

extern crate gpui_kit as gpui;

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use nervedeck_api::client::{self, Engine};
use nervedeck_api::pipe::{ToEngine, ToWindow};
use nervedeck_api::Request;
use serde_json::Value;

mod about;
mod add;
mod arrange;
mod canvas;
mod cells;
mod combo;
mod devices;
mod document;
mod engine;
mod files;
mod first_run;
mod form;
mod frame;
mod goto;
mod icons;
mod inspector;
mod legal;
mod notices;
mod parts;
mod picker;
mod pictures;
mod plugin_settings;
mod plugins;
mod profiles;
mod rules;
mod settings;
mod shortcut;
mod tile;
mod tour;
#[cfg(test)]
mod tests;

/// `log_panics`: write a panic to the log, before anything here can panic.
pub fn run(log_panics: fn()) {
    let Some((engine, from)) = client::connect() else {
        eprintln!("NerveDeck starts its window by itself: run it without --window");
        std::process::exit(2);
    };
    let _ = log::set_boxed_logger(Box::new(client::Logger(engine.clone())));
    log::set_max_level(log::LevelFilter::Debug);
    log_panics();

    let (tx, said) = futures::channel::mpsc::unbounded();
    let listener = engine.clone();
    std::thread::Builder::new()
        .name("nervedeck-engine".into())
        .spawn(move || listener.listen(from, |message| drop(tx.unbounded_send(message))))
        .expect("a thread for the engine's messages");

    gpui_kit::application().with_assets(icons::Assets).with_quit_mode(QuitMode::LastWindowClosed).run(move |cx| {
        gpui_kit::init(cx);
        frame::init(cx);
        let sender = engine.clone();
        engine::connect(cx, move |request, then| sender.ask(request, then));
        cx.spawn(async move |cx| {
            if let Err(e) = show(&engine, said, cx).await {
                log::error!("The window could not be opened: {e:#}");
                std::process::exit(3);
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Open the window and pass on what the engine says, until it says to close or is gone.
async fn show(engine: &Arc<Engine>, mut said: UnboundedReceiver<ToWindow>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    // First, so the window opens in the right colours.
    let settings = cx.update(|cx| engine::ask::<String>(Request::GetSettings {}, cx)).await;
    let settings: Value = settings.ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    // Whether the license has to be read first.
    let terms = cx.update(|cx| engine::ask::<Value>(Request::GetTermsStatus {}, cx)).await;
    let first_run = match terms {
        Ok(terms) => first_run::plan(&settings, &terms),
        Err(e) => {
            log::error!("It isn't known whether the license was accepted: {e}");
            None
        }
    };
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
            window_min_size: Some(size(px(960.), px(640.))),
            // Without this KDE puts a title bar of its own above ours.
            window_decorations: Some(WindowDecorations::Client),
            // The name of the desktop file: the panel takes the icon from it.
            app_id: Some("NerveDeck".into()),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("NerveDeck");
            cx.new(|cx| frame::Frame::new(&settings, first_run, window, cx))
        })
    });
    let (window, frame) = opened.await?;
    log::info!("The window is open");
    engine.tell(&ToEngine::Shown)?;
    while let Some(message) = said.next().await {
        match message {
            ToWindow::Event(event) => window.update(cx, |_, window, cx| frame.update(cx, |frame, cx| frame.hear(event, window, cx)))?,
            ToWindow::Show => {
                window.update(cx, |_, window, cx| {
                    cx.activate(true);
                    window.activate_window();
                })?;
                engine.tell(&ToEngine::Shown)?;
            }
            // A plugin's own settings page that this window can't draw: the browser shows it.
            ToWindow::OpenPage { title, url, .. } => {
                log::info!("The settings page of {title} opens in the browser");
                cx.update(|cx| cx.open_url(&url));
            }
            ToWindow::Close => {
                window.update(cx, |_, window, cx| frame.update(cx, |frame, cx| frame.finish(window, cx)))?;
                break;
            }
            ToWindow::Answer { .. } => {}
        }
    }
    Ok(())
}
