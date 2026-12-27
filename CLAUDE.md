# NerveDeck — working rules

NerveDeck is a desktop app for **Windows, macOS and Linux**. The engine is `crates/nervedeck-host`: it runs
without a window and depends on no window toolkit, keep it that way. The window is a process of
its own (the same program with `--window`), Tauri for now (`app/src-tauri/`, React UI in `app/src/`); it owns no data
and may crash or be closed at any time. The window that replaces it, `crates/nervedeck-ui`, is drawn with GPUI and is the one that
opens on Linux; `NERVEDECK_WINDOW=web` opens the old page there instead, until it is deleted. It never depends on `nervedeck-host`. What it may ask and what it is told is one list, `crates/nervedeck-api`; the
engine answers in `requests.rs`. On Linux the engine's process has nothing of Tauri (`program.rs`, `instance.rs`,
`tray.rs` in `nervedeck-host`); on Windows and macOS it still does (`app/src-tauri/src/engine.rs`). Releases: `.github/workflows/release.yml` (GitHub releases; `install.sh` on macOS and Linux,
the unsigned NSIS installer on Windows).

## Rule 1: keystrokes are the last resort

Built-in actions (`crates/nervedeck-host/src/native_compiler.rs`, `crates/nervedeck-core/src/action.rs`,
listed in `crates/nervedeck-core/src/actions.json`, for both windows) and every plugin must not be implemented as a keyboard
shortcut when a stable route exists. The app in focus can capture a chord, users remap or disable
shortcuts, layouts move keys, and injected keys differ from hardware ones.

Use, in this order:

1. **An OS API** — Windows: Win32/COM/WinRT (`windows-sys`, e.g. `LockWorkStation`, audio
   endpoints); macOS: public frameworks (CoreAudio, CoreGraphics, AppKit, Accessibility);
   Linux: the kernel (evdev, uinput) and freedesktop D-Bus APIs (logind, MPRIS, portals,
   FileManager1).
2. **A long-stable private OS entry point**, resolved with `dlsym`/`GetProcAddress` when called, so
   its absence is an error and never a launch failure (macOS lock: `SACLockScreenImmediate`).
3. **The app's own interface or connection** — local API, IPC pipe/socket (Discord RPC),
   websocket (OBS), HTTP (VLC), AppleScript, or pressing its menu item through Accessibility.
4. **Launching the system tool or URI** — `ms-screenclip:`, `ms-settings:`, `shell:::{CLSID}`,
   `open -b com.apple.screenshot.launcher`.
5. **A keystroke** only when none of these exists. Comment why next to it, prefer chords the OS
   reserves (handled before any app), and for system shortcuts post the user's configured binding.

Keystrokes are right when the action *is* typing: the user's own Keybind action and its presets,
and media/volume keys (they go to the OS media session and volume HUD, not to an app; on macOS
the MediaRemote API is restricted to Apple's apps since 15.4).

## Rule 2: every OS stays working

- One `cfg` seam per concern (`windows.rs` / `macos.rs` / `linux.rs`); callers stay platform-neutral.
- Wire formats are Windows-shaped: trigger ids stay `k:<Windows VK>`; macOS translates `kVK_*`
  through `nervedeck_core::macos::KEYS`, so saved bindings are identical on every OS.
- Unsupported means hidden, not broken: actions and plugins declare `platforms`, pickers hide what
  this OS can't run, and the backend returns a clear error instead of a silent `Ok`.
- Don't regress Windows while working on macOS: run `scripts/check-windows-from-mac.sh` (no
  warnings) and `cargo test --workspace` before finishing. The script also runs from Linux; swap
  the target for `aarch64-apple-darwin` to type-check macOS the same way. If a build cache holds
  paths from an old checkout location, `cargo clean` the packages whose `target/*/build/*/output`
  mention it.

## Test builds stay away from the installed app

`NERVEDECK_HOME=/absolute/folder` starts a second, separate NerveDeck: its data is in that folder, and the sockets, the
"already running" check and the ports are its own (`test_home` in `nervedeck-core/src/config.rs`). Always set it when
running a build by hand; without it a build uses the user's real profiles and takes over the installed app's sockets.
A name or port that exists once per user must go through `config::instance_suffix` or `config::is_test_home`, and
what belongs to the installed app only (start on login, updates) is behind `config::is_installed_app`.
Still shared: the keyboard hooks, a Stream Deck's USB connection, and plugins' sign-ins (the OS credential store).

## Device link (phone remote)

The phone link is not written here: the protocol, the Noise link, the session engine and the
WebSocket transport are the `NerveDeck/nervedeck-link` crates (a git dependency pinned by
`rev` in `crates/nervedeck-host/Cargo.toml`).
`control_gateway.rs` is the app's `LinkBackend`: paired devices (`web_clients.rs`), the pairing
prompt, a device's input thread, and `dispatch_command`, which matches `Command` with no wildcard.
Which command or input needs which mode is data in the protocol crate, not a `match` here. The wire
is frozen to the shipped phone (see that repo's `COMPAT.md`); no device or adapter code lives in
this repo.

## Profile state: one processed snapshot, clients are pointers

The host keeps **one processed copy of every profile** (`Snap` in `deck_views.rs`), built by the one resolver in `nervedeck_core::deck_view`
(`process_profile`, `resolve_slice_view`). A processed profile has a page per container (the profile,
each folder, each dial slot); every tile on it is final: title already filtered by the Show title
switches of the container and the item, icon, error, slider, a dial slot's window and position.
It is rebuilt when the profile is saved (`on_profiles`) or the live state of an
instance in it changes (`on_state`), and only a result that differs is sent.

A **client** (phone, plugin device, a menu among them, the editor's canvas) holds only a pointer: its
active profile (and open folder or slot), the grid it reported, its lock. It reads its page of the
snapshot and is sent changes to it. The editor's canvas is a client too (`deck_preview_open`); editing is a separate pipeline (save the profile, and the new page arrives like
any other change). **No client resolves anything**: no title rule, no Show title logic, no slot or
folder handling in JS or in a device plugin: if a drawing needs it, the host's tile carries it.
A client's own state (a wheel's selected action, a stack's current dial, its profile, folder, lock) is
never part of the snapshot and never reaches another client: the processed slot holds all its actions,
a device is sent all of them (`dial.all`) and keeps what is in front itself, telling the host only which
action to run (`dial_item`); the editor's canvas shows the first (`apply_pos`). A preview is never linked to a device.

## Menus: devices on demand

The host draws no menu. A menu (the radial one, `nervedeck-plugins`) is a plugin's device that is only there
when asked for (`"OnDemand": true`, the protocol is `nervedeck_protocol::device::on_demand`). It shows profiles
like any other device; the profile type `radial` is the host's own, so a ring belongs to no plugin.

- **The host owns the shortcut and the keyboard, the plugin owns the window.** `on_demand.rs` is one opening, from
  the shortcut to the last released key; `menu.rs` connects it to the app. Placing, drawing, hovering and giving
  the focus back are the plugin's.
- **The keys are always released.** Every way an opening can end goes through `Sessions::end`, which lets go of the
  keys first. A plugin that does not answer is restarted.
- A plugin only gets the menu's own keys, and only while its menu is open. The hooks run only while a menu's
  shortcut is armed or one is being recorded.
- What is chosen runs in the window the menu was opened over, after the focus is back there.
- The names `open_overlay`, `close_overlay` and `nervedeck-app --overlay…` are public and stay.

## Signals (context for profile rules)

What decides which profile a device shows is data, not a fixed struct: **signals**
(`crates/nervedeck-events`). The OS ones are `core.window.app` / `.title` / `.state`
(`sources.rs`, on `nervedeck-os`); a plugin declares its own in its manifest
(`signals`) and reports them with `signal` / `signal_clear` frames (`nervedeck-sdk`
`nervedeck-protocol/src/signals.rs`). The `Bus` keeps the last value of each. A signal has a value,
or none (never reported, cleared, plugin not running): a rule never holds on "none", negated or not.
`app_state`-style host logic lives in `crates/nervedeck-host/src/signals.rs`; the rules are
`nervedeck-core/src/auto_open.rs` (`kind: "signal"` tests any signal).

- Signals are **push only**: a source reports its value when it starts watching and on every
  change, and nothing reads one on demand (no sampling, no polling). A value with no event or hook
  behind it is not a signal. Sources run only while a rule uses them (`signals::update`).
- Each device re-picks its profile among its own when a signal changes (`deck_views::on_signals`)
  and is told only when its pick moved; a lock holds, and a manual switch holds until the pick
  changes. A menu matches its rules in memory as it opens, against the bus's last
  values, and keeps its profile until it closes.
- Signal ids are `<namespace>.<name>`, never tied to a plugin id (plugins ship per OS); `core.` is
  ours. A plugin must not report values outside its declared `enum` options; the host drops them.
- A signal read from the OS belongs in `nervedeck-events::sources` (one source, one place), not in a
  rule's matcher or in a device's code.

## Icons

Every screen that draws a tile gets a **processed image**, never a ref: the host
(`crates/nervedeck-icons`, `crates/nervedeck-host/src/icon_assets.rs`) renders Lucide/SVG live in the ink the
screen needs and processes every imported image once (a PNG atlas: frames side by side, GIF is the only
animation, 20 frames max). A file whose glyph is drawn small, with room for a title (Stream Deck key art), is
sent as its glyph, sized like a Lucide icon, and a plain white or black one is redrawn where it would vanish; what a
plugin pushes as it runs keeps its own framing. Screens draw descriptors (`app/src/lib/iconImage.js`, the phone's `AtlasIcon`);
do not add ref/format/tint logic to a consumer. New import paths go through `save_custom_icon`.
There are no themes. A Lucide icon is drawn in white on a plugin's device (`KEY_INK`) and on a phone in the ink for the mode the
phone shows (`appearance::phone_ink`). The phone's mode is its own setting: it says `appearance: "dark" | "light"` with
`deck_view_open`, and with the intent `set_appearance` when it changes. It never sends an ink. **This PC's dark or light is said
once**, in `appearance.rs`: the `appearance` setting, where "system" is what the OS says (`nervedeck_core::system_mode`, pushed, no
window needed). A phone that says no mode (1.0) is told this PC's with its `theme` event and gets its icons for it, so its keys and
icons match. The editor's canvas says its own ink: white on the page's dark desk, the colour of the text in the GPUI window.
The phone fetches images by id over the link's binary mode (`get_icon_assets`). The config window's chrome
(`lib/icons.js`: picker, `Icon`, `IconWell`) still resolves refs with `get_icons_for_refs`.

## No built-in credentials

NerveDeck ships no API keys, OAuth client IDs or secrets and runs no server. A feature that talks to an
account-based service takes the user's own credential, kept in the OS credential store; nothing is baked in
at build time. Updates come from this repository's GitHub releases (`updates.rs`), the plugin
registry from `nervedeck-registry`'s GitHub Pages.
