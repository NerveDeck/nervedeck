// The body of `tray(tx)` on Windows and macOS (included by both).
{
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let (show, quit) = (MenuItem::new("Show window", true, None), MenuItem::new("Quit", true, None));
    let menu = Menu::new();
    menu.append_items(&[&show, &quit])?;
    let (show, quit) = (show.id().clone(), quit.id().clone());
    let clicks = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = clicks.send(Event::Open { token: None, why: "tray click" });
        }
    }));
    let choices = std::sync::Mutex::new(tx);
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let tx = choices.lock().unwrap();
        if e.id == show {
            let _ = tx.send(Event::Open { token: None, why: "tray menu" });
        } else if e.id == quit {
            let _ = tx.send(Event::Quit);
        }
    })));
    let (rgba, w, h) = crate::icon_rgba();
    Ok(TrayIconBuilder::new()
        .with_icon(tray_icon::Icon::from_rgba(rgba, w, h)?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(crate::NAME)
        .build()?)
}
