//! Mouse and keyboard for a hidden KWin session (KWIN_WAYLAND_NO_PERMISSION_CHECKS=1), to test windows
//! without touching the desktop: `poke move 100 200 wheel 1 click 100 200 wait 500 key 30`.
//!
//! Buttons are `left`, `right` and `middle`; `wheel` counts notches, away from you is positive (the window GPUI draws
//! ignores it: KWin does not say that it comes from a wheel). Keys are
//! Linux key codes; `shift+30` holds shift, `ctrl+30` holds Ctrl.
use wayland_client::{globals::registry_queue_init, protocol::wl_registry, Connection, Dispatch, QueueHandle};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput as Fake;

struct App;
impl Dispatch<wl_registry::WlRegistry, wayland_client::globals::GlobalListContents> for App {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &wayland_client::globals::GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
wayland_client::delegate_noop!(App: ignore Fake);

fn button(name: &str) -> u32 {
    match name {
        "left" => 0x110,
        "right" => 0x111,
        "middle" => 0x112,
        other => panic!("no button '{other}'"),
    }
}

fn main() {
    let conn = Connection::connect_to_env().expect("a Wayland session");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("its globals");
    let fake: Fake = globals.bind(&queue.handle(), 4..=4, ()).expect("KWin's test input");
    fake.authenticate("poke".into(), "testing".into());
    let mut go = |ms: u64| {
        queue.roundtrip(&mut App).expect("KWin answers");
        std::thread::sleep(std::time::Duration::from_millis(ms));
    };
    let mut args = std::env::args().skip(1);
    while let Some(verb) = args.next() {
        let mut word = || args.next().expect("more after the verb");
        macro_rules! n {
            () => {
                word().parse::<f64>().expect("a number")
            };
        }
        match verb.as_str() {
            "move" => {
                fake.pointer_motion_absolute(n!(), n!());
                go(30);
            }
            "down" | "up" => {
                fake.button(button(&word()), (verb == "down").into());
                go(30);
            }
            // Where the pointer is.
            "press" => {
                let which = button(&word());
                fake.button(which, 1);
                go(40);
                fake.button(which, 0);
                go(60);
            }
            "click" => {
                fake.pointer_motion_absolute(n!(), n!());
                go(80);
                fake.button(button("left"), 1);
                go(40);
                fake.button(button("left"), 0);
                go(120);
            }
            "drag" => {
                let (x1, y1, x2, y2) = (n!(), n!(), n!(), n!());
                fake.pointer_motion_absolute(x1, y1);
                go(80);
                fake.button(button("left"), 1);
                for i in 0..=20 {
                    let t = i as f64 / 20.;
                    fake.pointer_motion_absolute(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t);
                    go(16);
                }
                fake.button(button("left"), 0);
                go(120);
            }
            "wheel" => {
                let notches = n!();
                for _ in 0..notches.abs() as u32 {
                    fake.axis(0, -15. * notches.signum());
                    go(30);
                }
            }
            "wait" => go(n!() as u64),
            "key" => {
                let k = word();
                let (held, k) = match k.split_once('+') {
                    Some(("shift", k)) => (Some(42), k),
                    Some(("ctrl", k)) => (Some(29), k),
                    _ => (None, k.as_str()),
                };
                let k: u32 = k.parse().expect("a key code");
                if let Some(held) = held {
                    fake.keyboard_key(held, 1);
                }
                fake.keyboard_key(k, 1);
                go(20);
                fake.keyboard_key(k, 0);
                if let Some(held) = held {
                    fake.keyboard_key(held, 0);
                }
                go(30);
            }
            other => panic!("unknown: {other}"),
        }
    }
}
