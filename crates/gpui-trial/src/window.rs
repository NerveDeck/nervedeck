//! The window process: everything 4.2 has to see working, and a checklist whose answers go to the log.

use crate::ipc::{self, ToEngine, ToWindow};
use crate::os;
use gpui_kit::component::{button::*, input::{Input, InputState}, switch::Switch, *};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use futures::StreamExt as _;
use std::sync::{Mutex, OnceLock};

/// The only way to the engine. Nothing else in this process has the pipe.
static ENGINE: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

fn tell(m: ToEngine) {
    if let Some(pipe) = ENGINE.get() {
        let _ = ipc::write(&mut *pipe.lock().unwrap_or_else(|e| e.into_inner()), &m);
    }
}

fn say(line: impl Into<String>) {
    tell(ToEngine::Log(line.into()));
}

const CHECKS: &[&str] = &[
    "The window came to the front when it opened",
    "It comes to the front again from the tray icon, with another window over it",
    "Starting the program a second time also brings it to the front",
    "Typing accents works (é, ü, ñ, dead keys), and so does the emoji panel or an input method",
    "Open file shows the system's dialog, and the file appears below",
    "Dragging one tile onto another swaps them",
    "Text stays sharp after moving to a screen with another scaling",
    "System, Dark and Light each look right",
];

struct Trial {
    text: Entity<InputState>,
    tiles: Vec<usize>,
    file: SharedString,
    note: SharedString,
    answers: Vec<Option<bool>>,
    system: bool,
    drawn: bool,
}

#[derive(Clone)]
struct Tile(usize, Point<Pixels>);

impl Render for Tile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.1.x - px(28.)).pt(self.1.y - px(28.)).child(
            div().size(px(56.)).rounded(cx.theme().radius_lg).bg(cx.theme().primary).opacity(0.7),
        )
    }
}

impl Trial {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |this, window, cx| {
            say(format!("the system's mode is now {:?}", window.appearance()));
            if this.system {
                Theme::sync_system_appearance(Some(window), cx);
            }
        })
        .detach();
        Self {
            text: cx.new(|cx| InputState::new(window, cx).placeholder("Type é ü ñ 漢字 and an emoji")),
            tiles: (0..8).collect(),
            file: "No file chosen".into(),
            note: "".into(),
            answers: vec![None; CHECKS.len()],
            system: true,
            drawn: false,
        }
    }

    fn mode(&mut self, mode: Option<ThemeMode>, window: &mut Window, cx: &mut Context<Self>) {
        self.system = mode.is_none();
        match mode {
            Some(m) => Theme::change(m, Some(window), cx),
            None => Theme::sync_system_appearance(Some(window), cx),
        }
    }

    fn choose(&mut self, save: bool, cx: &mut Context<Self>) {
        let answer = |this: &mut Self, r: String, cx: &mut Context<Self>| {
            say(format!("file dialog: {r}"));
            this.file = r.into();
            cx.notify();
        };
        if save {
            let home = std::env::current_dir().unwrap_or_default();
            let path = cx.prompt_for_new_path(&home, Some("profile.ndprofile"));
            cx.spawn(async move |this, cx| {
                let r = format!("{:?}", path.await);
                let _ = this.update(cx, |t, cx| answer(t, r, cx));
            })
            .detach();
        } else {
            let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
            cx.spawn(async move |this, cx| {
                let r = format!("{:?}", paths.await);
                let _ = this.update(cx, |t, cx| answer(t, r, cx));
            })
            .detach();
        }
    }
}

fn section(title: &'static str) -> Div {
    v_flex().gap_2().child(div().font_semibold().child(title))
}

impl Render for Trial {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.drawn, true) {
            // The next frame is asked for once this one is on the screen.
            window.on_next_frame(|window, _| {
                let gpu = window.gpu_specs().map(|g| format!("{} ({})", g.device_name, g.driver_info)).unwrap_or_else(|| "not named by GPUI here".into());
                tell(ToEngine::Painted { about: format!("Graphics: {gpu}. Scaling: {}", window.scale_factor()) });
            });
        }
        let border = cx.theme().border;
        let tiles = h_flex().gap_2().children(self.tiles.iter().enumerate().map(|(place, n)| {
            div()
                .id(("tile", place))
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(border)
                .bg(cx.theme().secondary)
                .cursor_grab()
                .drag_over::<Tile>(|s, _, _, cx| s.border_color(cx.theme().primary))
                .on_drag(Tile(place, Point::default()), |t, at, _, cx| cx.new(|_| Tile(t.0, at)))
                .on_drop(cx.listener(move |t, from: &Tile, _, cx| {
                    t.tiles.swap(from.0, place);
                    say(format!("tile dragged from place {} to {}", from.0 + 1, place + 1));
                    cx.notify();
                }))
                .child(format!("{}", n + 1))
        }));
        let checks = CHECKS.iter().enumerate().map(|(i, text)| {
            let answer = |ok: bool| {
                move |t: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    t.answers[i] = Some(ok);
                    say(format!("CHECK {}: {}", if ok { "works" } else { "BROKEN" }, CHECKS[i]));
                    cx.notify();
                }
            };
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().child(*text))
                .child(Button::new(("yes", i)).small().label("Works").when(self.answers[i] == Some(true), |b| b.primary()).on_click(cx.listener(answer(true))))
                .child(Button::new(("no", i)).small().label("Broken").when(self.answers[i] == Some(false), |b| b.danger()).on_click(cx.listener(answer(false))))
        });
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(crate::NAME))
            .child(
                v_flex()
                    .id("body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .gap_6()
                    .child(section("This window").child(self.note.clone()).child(format!("Scaling now: {}", window.scale_factor())))
                    .child(section("Text").child(Input::new(&self.text)).child(format!("It holds: {}", self.text.read(cx).value())))
                    .child(
                        section("Files").child(
                            h_flex()
                                .gap_2()
                                .child(Button::new("open").label("Open file").on_click(cx.listener(|t, _, _, cx| t.choose(false, cx))))
                                .child(Button::new("save").label("Save file").on_click(cx.listener(|t, _, _, cx| t.choose(true, cx))))
                                .child(div().text_color(cx.theme().muted_foreground).child(self.file.clone())),
                        ),
                    )
                    .child(section("Dragging").child(tiles))
                    .child(
                        section("Appearance").child(
                            h_flex()
                                .gap_2()
                                .child(Button::new("system").label("System").on_click(cx.listener(|t, _, w, cx| t.mode(None, w, cx))))
                                .child(Button::new("dark").label("Dark").on_click(cx.listener(|t, _, w, cx| t.mode(Some(ThemeMode::Dark), w, cx))))
                                .child(Button::new("light").label("Light").on_click(cx.listener(|t, _, w, cx| t.mode(Some(ThemeMode::Light), w, cx))))
                                .child(Switch::new("a-switch").checked(true).label("A switch")),
                        ),
                    )
                    .child(section("Checklist (your answers go into the log)").children(checks))
                    .child(
                        section("A crash must not take the engine with it").child(
                            h_flex().child(Button::new("crash").danger().label("Crash this window").on_click(|_, _, _| panic!("the crash button"))),
                        ),
                    ),
            )
    }
}

pub fn run() {
    let _ = ENGINE.set(Mutex::new(os::take_stdout()));
    // GPUI's own log goes to stderr, which the engine reads too.
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,naga=warn,wgpu_hal=error,zbus=warn,tracing=warn")).format_timestamp(None).try_init();
    std::panic::set_hook(Box::new(|p| {
        eprintln!("{p}");
        tell(ToEngine::Failed(p.to_string().replace('\n', " ")));
    }));
    println!("a stray line on stdout, which must not reach the pipe");
    #[cfg(target_os = "macos")]
    say(format!("Accessibility permission, window: {}", os::accessibility()));

    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        while let Ok(Some(m)) = ipc::read::<ToWindow>(&mut stdin) {
            if tx.unbounded_send(Some(m)).is_err() {
                return;
            }
        }
        // The engine is gone: so are we.
        let _ = tx.unbounded_send(None);
    });

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).with_quit_mode(QuitMode::LastWindowClosed).run(move |cx| {
        gpui_kit::init(cx);
        Theme::sync_system_appearance(None, cx);
        let mut options = TitleBar::window_options();
        options.window_bounds = Some(WindowBounds::centered(None, size(px(860.), px(820.)), cx));
        if let Some(t) = options.titlebar.as_mut() {
            t.title = Some(crate::NAME.into());
        }
        options.app_id = Some("dev.nervedeck.gpui-trial".into());
        #[cfg(target_os = "linux")]
        {
            options.window_decorations = Some(WindowDecorations::Client);
        }
        cx.spawn(async move |cx| {
            let opened = cx.update(|cx| gpui_kit::open_window(options, cx, |w, cx| cx.new(|cx| Trial::new(w, cx)))).await;
            let (window, view) = match opened {
                Ok(w) => w,
                Err(e) => {
                    tell(ToEngine::Failed(format!("{e:#}")));
                    std::process::exit(3);
                }
            };
            let _ = window.update(cx, |_, w, cx| {
                cx.activate(true);
                w.activate_window();
            });
            while let Some(m) = rx.next().await.flatten() {
                match m {
                    ToWindow::Raise => {
                        let _ = window.update(cx, |_, w, cx| {
                            cx.activate(true);
                            w.activate_window();
                        });
                    }
                    ToWindow::Note(t) => drop(view.update(cx, |v, cx| {
                        v.note = t.into();
                        cx.notify();
                    })),
                    ToWindow::Close => break,
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
