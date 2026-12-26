//! Linux: the tray icon, a StatusNotifierItem over D-Bus. On a thread of its own: the app's start must not
//! wait for D-Bus, and at login the panel may come up after the app.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ksni::blocking::TrayMethods;

use crate::host::Host;

/// How long a panel may take to come up after the app. Without one, a window that was not asked for is
/// better than an app nobody can find.
const PANEL: Duration = Duration::from_secs(15);

/// `hidden`: the app started without its window.
pub fn start(app: &Host, hidden: bool) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("nervedeck-tray".into()).spawn(move || {
        let shown = Arc::new(AtomicBool::new(true));
        let tray = Tray { app: app.clone(), shown: shown.clone() };
        if let Err(e) = tray.assume_sni_available(true).spawn() {
            log::warn!("No tray icon: {e}");
            shown.store(false, SeqCst);
        }
        if hidden && !comes_up(&shown, PANEL) {
            log::warn!("This desktop shows no tray icon, so NerveDeck opens its window");
            app.show_window(None);
        }
    });
}

fn comes_up(shown: &AtomicBool, patience: Duration) -> bool {
    let end = Instant::now() + patience;
    while !shown.load(SeqCst) && Instant::now() < end {
        std::thread::sleep(patience / 100);
    }
    shown.load(SeqCst)
}

struct Tray {
    app: Host,
    shown: Arc<AtomicBool>,
}

impl Tray {
    fn show_window(&self) {
        // KDE sends the click's token next to the click, not before it.
        let token = (0..20).find_map(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            ksni::current_xdg_activation_token()
        });
        self.app.show_window(token.as_deref());
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "nervedeck".into()
    }

    fn title(&self) -> String {
        "NerveDeck".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "NerveDeck".into(), ..Default::default() }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [&include_bytes!("../../../app/src-tauri/icons/32x32.png")[..], include_bytes!("../../../app/src-tauri/icons/128x128.png")]
            .into_iter()
            .filter_map(|png| {
                let image = image::load_from_memory(png).ok()?.into_rgba8();
                let (width, height) = (image.width() as i32, image.height() as i32);
                let mut data = image.into_raw();
                data.chunks_exact_mut(4).for_each(|p| p.rotate_right(1)); // RGBA to ARGB
                Some(ksni::Icon { width, height, data })
            })
            .collect()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.show_window();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem { label: "Show Config".into(), activate: Box::new(|t: &mut Self| t.show_window()), ..Default::default() }.into(),
            StandardItem { label: "Quit".into(), activate: Box::new(|t: &mut Self| t.app.shell().quit()), ..Default::default() }.into(),
        ]
    }

    fn watcher_online(&self) {
        log::info!("The tray icon is shown");
        self.shown.store(true, SeqCst);
    }

    fn watcher_offline(&self, why: ksni::OfflineReason) -> bool {
        log::info!("No panel to show the tray icon in: {why:?}");
        self.shown.store(false, SeqCst);
        true // it may come (back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn a_late_panel_is_waited_for_but_not_for_ever() {
        let shown = Arc::new(AtomicBool::new(false));
        assert!(!comes_up(&shown, Duration::from_millis(20)));
        let panel = shown.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            panel.store(true, SeqCst);
        });
        assert!(comes_up(&shown, Duration::from_secs(20)));
    }

    #[test]
    fn the_icon_is_there() {
        let tray = Tray { app: Host::new("1.2.3".into()), shown: Default::default() };
        let sizes: Vec<_> = tray.icon_pixmap().iter().map(|i| (i.width, i.height, i.data.len())).collect();
        assert_eq!(sizes, [(32, 32, 32 * 32 * 4), (128, 128, 128 * 128 * 4)]);
    }
}
