# NerveDeck

[![CI](https://github.com/NerveDeck/nervedeck/actions/workflows/ci.yml/badge.svg)](https://github.com/NerveDeck/nervedeck/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/NerveDeck/nervedeck?display_name=tag)](https://github.com/NerveDeck/nervedeck/releases)
[![Downloads](https://img.shields.io/github/downloads/NerveDeck/nervedeck/total)](https://github.com/NerveDeck/nervedeck/releases)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)
[![Stars](https://img.shields.io/github/stars/NerveDeck/nervedeck?style=flat)](https://github.com/NerveDeck/nervedeck/stargazers)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-buy_me_a_coffee-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/codewrath)
[![GitHub Sponsors](https://img.shields.io/badge/GitHub_Sponsors-sponsor-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/HarshalKudale)

NerveDeck is a hotkey-triggered desktop overlay launcher and control deck for Windows, macOS and Linux, built with Tauri, a Rust backend, and a React frontend. Press a keybind, pick an action from a floating overlay above your current app, and NerveDeck closes immediately so you can continue working. It runs plugins written for the Stream Deck plugin protocol, works with Stream Deck hardware, and turns your phone into a deck.

NerveDeck is free software (GNU AGPL 3.0). It has no accounts, no telemetry and no servers of its own: releases come from GitHub, and plugins that talk to a web service use your own credentials.

## Install

| System | How |
|---|---|
| **Windows** 10+ (x64) | Download `NerveDeck_<version>_x64-setup.exe` from the [latest release](https://github.com/NerveDeck/nervedeck/releases/latest). It installs for your user only and the app updates itself from GitHub. The installer is unsigned, so Windows SmartScreen may warn: choose "More info", then "Run anyway". |
| **macOS** 13+ (Apple silicon and Intel) | `curl -fsSL https://raw.githubusercontent.com/NerveDeck/nervedeck/master/install.sh \| sh` |
| **Linux** x86_64, GNOME or KDE Plasma (deb, rpm or Arch) | the same command |

[Read the script](install.sh) before you run it if you like: it downloads the right file from the
[latest release](https://github.com/NerveDeck/nervedeck/releases/latest), checks it against the release's
`SHA256SUMS.txt` and installs it (on Linux through your package manager, with `sudo`). Pin a version with
`NERVEDECK_VERSION=0.6.0`, and remove NerveDeck with `sh install.sh --uninstall`. The app updates itself
from the same releases; running the command again also updates.

Every release file also has a build provenance attestation, so you can check that GitHub Actions built it
from this repository: `gh attestation verify <file> --repo NerveDeck/nervedeck`.

**macOS builds are not signed with an Apple Developer ID** (they get a free ad-hoc signature). macOS ties
Accessibility and Input Monitoring permissions to an app's signature, so after an update it may ask you to
allow NerveDeck again in System Settings → Privacy & Security.

## What NerveDeck is

NerveDeck is designed for fast, muscle-memory-driven workflows on Windows:

- a floating overlay that sits above all other windows
- per-overlay hotkeys for instant access
- assign actions to wheel slices or Deck slots
- app-aware profile switching based on the foreground process or window title
- plugin-powered actions ranging from local shortcuts to third-party integrations

NerveDeck supports two overlay types:

- **Overlay** — concentric arc rings with wedge slices
- **Deck** — an 8×8 deck that can be sticky, hotkey-toggled, or opened remotely from a browser on the same LAN

## Feature overview

### Overlay-driven launcher

NerveDeck overlays are intended to be fast to open, fast to read, and fast to dismiss.
A typical flow looks like this:

1. Press the overlay hotkey.
2. The overlay appears above every other window.
3. Select a slice or cell.
4. NerveDeck runs the assigned action.
5. The overlay closes, unless configured to stay open.

### Profiles

Profiles are named collections of slices/actions. Each overlay can have multiple assigned profiles, and NerveDeck can auto-switch between them by detecting the active app using:

- process name
- window title

This lets you reuse one hotkey while showing different command sets for different apps.

### Folders

Folders are sub-overlays linked from a slice.

- **Overlay**: folders nest to any depth (a folder can hold folders).
- **Deck**: one level; a deck folder (or dynamic wheel) can only sit on a profile.

### Plugins

NerveDeck is extended with plugins: native executables built with the Rust SDK
([nervedeck-sdk](https://github.com/NerveDeck/nervedeck-sdk)). NerveDeck starts each plugin and talks to
it over a local WebSocket (the Stream Deck plugin contract).

NerveDeck itself ships with common native actions such as:

- keyboard shortcuts
- app/file/folder launching
- running commands
- media keys (play/pause, next/previous, volume, and skip forward/back by a customizable number of seconds via GSMTC)
- system actions
- opening web pages

External integrations are installed as `.nervedeck` bundles and can provide actions for services such as Discord, OBS, Zoom, or custom internal tooling.

### Web remote

Deck overlays can be opened from a phone or tablet browser on the same LAN. NerveDeck shows a connection URL, lets you approve or deny new devices, and mirrors the Deck overlay over WebSocket.

### System integration

NerveDeck also includes:

- a system tray icon
- a start-on-boot toggle
- per-overlay keybinds
- notifications
- plugin lifecycle controls

## Repository structure

```text
NerveDeck/
├── app/                    # React + Vite frontend
│   ├── src/
│   │   ├── components/     # WheelCanvas, MatrixCanvas, MatrixView, IconPicker
│   │   ├── config/         # Config screen: ConfigApp, TopBar, WheelEditor, SliceConfig, LibrarySidebar, ...
│   │   ├── overlay/        # OverlayApp (the floating window)
│   │   ├── web/            # WebApp (browser remote)
│   │   ├── lib/            # wheel/deck renderers, actions, icons, tauri bridge
│   │   └── locales/        # en.js (all UI strings)
│   └── src-tauri/          # The program: the engine with its tray icon, the window (a second process), packaging (Tauri)
├── crates/
│   ├── nervedeck-host/        # The engine: profiles, plugins, phones, devices, menus
│   ├── nervedeck-ui/          # The new window, drawn with GPUI (the only one on Linux)
│   ├── nervedeck-api/         # What the window asks the engine and what it is told
│   ├── nervedeck-core/        # config I/O, plugin registry, action execution
│   └── nervedeck-input/       # Windows hotkey / raw-input backend
└── nervedeck-icons/           # Legacy icon source (runtime now defaults to Lucide + theSVG)
```

## Requirements

### Runtime prerequisites

- Windows 10 or newer
- Microsoft WebView2 Runtime
- or macOS 11+
- or Linux with WebKitGTK 4.1 (see [Build on Linux](#build-on-linux))

### Build prerequisites

- Rust 1.82+
- Node.js 20+
- npm
- Tauri Windows build prerequisites

## Installation

### Runtime data location

NerveDeck stores runtime data in:

```text
%APPDATA%\NerveDeck\
```

This typically contains:

- overlay and profile configuration
- installed plugins
- plugin registry files
- cached plugin icons
- notifications and local runtime files

### Build from source

From the repository root:

```bash
cd NerveDeck
cd app
npm install
npm run build
cd ..
cargo tauri build
```

This builds the frontend with Vite and then packages the Tauri desktop application.

### Install on Linux by hand

Each [release](https://github.com/NerveDeck/nervedeck/releases) has a native package (~4 MB; it uses the
system WebKitGTK). `install.sh` picks one for you; to install one yourself:

```bash
sudo pacman -U nervedeck-bin-<version>-1-x86_64.pkg.tar.zst   # Arch, Manjaro, CachyOS, EndeavourOS
sudo apt install ./NerveDeck_<version>_amd64.deb              # Debian, Ubuntu, Mint, Pop!_OS
sudo dnf install ./NerveDeck-<version>-1.x86_64.rpm           # Fedora, openSUSE (zypper install)
```

To build the Arch package yourself: `cd packaging/arch && makepkg -si` (it downloads the release deb).

### Build on Linux

Works under X11 and Wayland (tested on Arch with KDE Plasma 6 on Wayland). The overlay runs through
XWayland.

1. **System packages**

   Arch:

   ```bash
   sudo pacman -S --needed base-devel rustup openssl systemd-libs libxkbcommon-x11 fontconfig vulkan-icd-loader
   rustup default stable
   ```

   Debian / Ubuntu 24.04+ (same list as CI):

   ```bash
   sudo apt install build-essential libxdo-dev libssl-dev libudev-dev libxkbcommon-x11-dev libfontconfig1-dev
   ```

   The window is drawn with Vulkan, so the PC needs a Vulkan driver (Mesa's, or NVIDIA's own).

   The tray icon needs a panel that shows such icons (GNOME: with the AppIndicator extension). Without
   one, NerveDeck opens its window instead of starting hidden; starting it again shows the window too.

2. **Run in development**

   ```bash
   NERVEDECK_HOME=/tmp/nd-test cargo run -p nervedeck-app    # NERVEDECK_HOME: a copy, not your real setup
   ```

3. **Release build**

   ```bash
   cargo build --release -p nervedeck-app                    # just the binary: target/release/nervedeck-app
   cargo deb -p nervedeck-app --no-build                     # the deb (cargo install cargo-deb)
   cargo generate-rpm -p app/src-tauri                       # the rpm (cargo install cargo-generate-rpm)
   ```

4. **Allow input access on first run.** Overlay keybinds read `/dev/input` and keyboard actions write
   `/dev/uinput`. Onboarding (or Settings → Permissions) has an **Allow** button that installs
   NerveDeck's udev rules (`app/src-tauri/linux/*.rules`) with one password prompt. They take effect
   immediately, with no re-login. The deb, rpm and Arch packages install the rules themselves, so only
   the bare binary needs this step.

Before finishing a change, also type-check the other OSes: `scripts/check-windows-from-mac.sh` runs
from Linux too (see `CLAUDE.md`).

## Overlay types in detail

### Overlay

Overlay is NerveDeck's flagship layout: a radial menu made of concentric rings and arc wedges. It is best when you want directional selection and strong spatial memory.

Good fits:

- launcher menus
- app-specific command rings
- game controls
- nested radial folders

### Deck

Deck is an 8×8 grid with 64 cells. It can behave like a software stream deck, remain visible as a sticky panel, or be opened remotely in a browser.

Good fits:

- stream deck style boards
- production controls
- persistent dashboards
- phone/tablet remote control surfaces

## Configuration UI guide

NerveDeck's main configuration experience is divided into a few core areas.

### Sidebar

The left sidebar organizes overlays, profiles, and folders.

Key elements:

- **overlay selector** dropdown
- **New Overlay** action
- **Profiles** section
- **Folders** section for Overlay
- **Deck Profiles** and **Deck Folders** for Deck
- assignment checkboxes to attach a profile to the active overlay

Use the sidebar to:

- create overlays and profiles
- switch what you are editing
- create folders/sub-wheels
- assign multiple profiles to one overlay
- open profile settings from the per-profile gear button

### TopBar

The top bar controls the currently selected overlay.

It includes:

- overlay name
- overlay type switcher: **Overlay / Deck** (each overlay's type can only switch between the two)
- overlay settings gear
- **Start on Boot** toggle
- keybind recorder
- **Plugins** button
- **Web Devices** button
- **Notifications** bell

### WheelEditor

WheelEditor is the main canvas preview/editor for the active profile or folder, even when the current overlay is not literally an overlay.

Common tasks in WheelEditor:

- preview the active layout
- drag actions from the right panel onto slices/cells
- click a slot to select it
- right-click for **Copy / Paste / Delete**
- visually inspect spacing and placement before using the overlay live

### SliceConfig

SliceConfig is the lower editor panel for the currently selected slot.

Fields include:

- **Icon**
- **Title**
- **Type**
- **Action**
- **Show title**
- **Auto close**
- color swatch

Some values may be owned or locked by the plugin backing the action.

### ActionPanel

The right sidebar is the searchable action palette.

It provides:

- all available actions grouped by plugin/category
- search/filtering
- drag-and-drop placement onto wheel slices or grid cells

## Slice types

| Type | What it does |
|------|-------------|
| Button | Runs one action on press |
| Toggle | Plugin-owned on/off or multi-state action; plugin pushes the state back |
| Hold | Plugin-owned hold lifecycle; `hold_start` on press and `hold_end` on release |
| Link | Opens a linked folder or sub-wheel |
| Multi | Runs several button actions simultaneously |
| Multi+ | Toggles several toggle actions simultaneously |

## Overlay settings

Open the gear icon in the TopBar to configure the active overlay.

Common options:

- **Default Profile** / **Default Deck Profile**
- **Delete Overlay**
- **Auto close**
- **Show labels**
- **Hide empty slices**
- **Sticky** (Deck only)

### Overlay geometry

Overlays expose size controls for:

- **Hub radius**
- **Ring gap**
- **Ring width**
- **Deadzone**

These control overall diameter, density, and selection feel.

### Color palette

Overlay color settings include:

- background
- tile/slice color
- border
- selected border
- label color
- advanced colors:
  - error
  - hub
  - hub outline
  - folder accent

## Profile settings

Each profile has its own settings menu from the sidebar gear icon.

Available options include:

- per-profile color overrides
- **Show name in hub**
- **Auto opens for** matching rules

### Auto opens for

Profiles can switch automatically based on the active app. A profile has a list of
conditions:

- **App is / is not**: part of the app's process name (the target button records the next
  app you switch to)
- **Window title has / doesn't have**: part of the window title
- **Pointer is in / not in** (overlay only): an area of the display the pointer is on, such as the
  left half, a corner, or a custom rectangle

Text matches anywhere and ignores case. Write `/pattern/flags` for a regular expression, for
example `/^(code|cursor)$/i` (flags `i m s x U`). With two or more conditions, choose whether
**all** or **any** must hold.

The global keybind opens the profile that matches best: the one with the most matching
conditions, then the one higher in the list, else the default profile. The deck follows the
focused window the same way (its rules have no pointer area, since it's a remote).

## Common workflows

### Create a new overlay

1. Click **New Overlay** — a dialog prompts for the overlay's name, keybind, and type.
2. Name the overlay.
3. Record a keybind.
4. Pick **Overlay** or **Deck**, then click **Create**.
5. Assign additional profiles from the sidebar checkboxes if needed.

Overlay and Deck each have their own profile+folder list. Switching an
overlay's type between them would strand it without any assigned profiles,
so the TopBar type switcher disables switching away from the current type.

### Add actions to a profile

1. Select a profile in the sidebar.
2. Search for an action in the ActionPanel.
3. Drag it onto a slot.
4. Select the placed slot.
5. Edit title, icon, behavior, and colors in SliceConfig.

### Create a folder link

1. Create the folder from the sidebar.
2. Select a slice **on a profile** (a folder can't hold a Link slice itself).
3. Change the slice type to **Link**.
4. Point it at the folder.

### Build app-aware overlays

A common setup is one overlay with multiple profiles for different contexts, for example:

- Browser
- VS Code
- OBS
- Game

Assign all of them to one overlay and let NerveDeck auto-switch based on the foreground application.

## Plugins

### NerveDeck Actions

NerveDeck includes native actions out of the box for common local tasks such as keyboard shortcuts, launching apps, media control, system actions, and opening web pages.

**Launch Shortcut** points a slice directly at an existing Windows shortcut file (`.lnk` or `.url`) instead of retyping its target:

- `.lnk` — resolved (via the `lnk` crate) to its target executable and launched exactly like **Launch App**, adopting the target exe's own icon.
- `.url` — parsed (via `configparser`) for its `URL=` and `IconFile=` entries; the URL is opened like **Open URL**, and the icon is resolved from `IconFile` (falling back to the site's favicon) and saved as a custom icon.

The shortcut file is re-parsed on every run, so editing it later (e.g. re-pointing it at a different app) takes effect without re-picking it.

### Installing external plugins

External plugins are distributed as `.nervedeck` bundles.

Install them by:

- dragging a `.nervedeck` file into the app, or
- using **Install .nervedeck** from the Plugins drawer

Once installed, their actions appear in the ActionPanel.

### Plugin setup flow

If a plugin requires credentials or initial configuration, NerveDeck shows a **Setup** button in the Plugins drawer. Complete the setup flow before trying to use its actions. A plugin can ask for setup again later (for example when a token expires); NerveDeck then stops it, marks its actions "Setup required" and shows a notification.

### Plugin data

Each plugin keeps its credentials, setup state and log in `%APPDATA%\NerveDeck\plugin-data\<id>\`. This folder survives plugin updates and reinstalls.

### Plugin process management

NerveDeck starts a plugin when one of its actions is placed (or first used) and stops it after a minute with nothing placed. A plugin that exits unexpectedly is restarted with backoff; after 5 crashes in 2 minutes it is marked **crashed** until you restart it. From the Plugins drawer you can start, stop or restart a plugin and open its log.

### Writing plugins

Plugins follow the Stream Deck plugin contract (a `manifest.json` and a program that talks to the app over a local WebSocket). [nervedeck-sdk](https://github.com/NerveDeck/nervedeck-sdk) writes them in Rust; [nervedeck-plugins](https://github.com/NerveDeck/nervedeck-plugins) holds NerveDeck's own. Load a built `.sdPlugin` folder with **Load unpacked**.

## Web Remote for Deck

To open a Deck overlay from a phone or tablet:

1. Select a Deck overlay.
2. Click the **Web Devices** button.
3. Open the shown LAN URL on a phone/tablet browser.
4. Approve the pending request in NerveDeck.
5. Use the Deck overlay remotely over the WebSocket connection.

The Web Devices view also shows:

- pending devices with approve/deny controls
- approved devices
- revoke controls for previously approved devices

NerveDeck must be running, and the phone must be on the same network.

### On other networks (VPNs and overlays)

The phone finds and reaches NerveDeck on any network the two share, not only your Wi-Fi:

- **Found automatically:** the computer advertises itself over mDNS (`_nervedeck._tcp`) on every
  network it is on, so the phone finds it on any Wi-Fi or Ethernet network (any subnet size), and on
  overlays that carry multicast (ZeroTier, Hamachi) where the phone's OS allows it.
- **Remembered addresses:** the pairing QR, and every connect afterwards, give the phone all of the
  computer's addresses (LAN, Tailscale, ZeroTier, Hamachi, WireGuard, …). The phone tries them all
  at once and recognises the computer by its id, so one computer on two networks stays one computer.
  This is what makes Tailscale and plain WireGuard work: they don't carry multicast.
- **By hand:** in the phone app, **Add by address** takes any IP or name, such as a Tailscale
  MagicDNS name.

Nothing new listens on the internet: the gateway is the same one, and a VPN only routes it inside
that VPN. The link stays end-to-end encrypted (Noise) and a new phone still needs your approval.

## Tray and background behavior

NerveDeck is designed to keep running in the background so overlays remain available even when the configuration window is closed.

Typical tray-based usage:

- keep NerveDeck running without occupying taskbar space
- open settings quickly from the tray
- rely on hotkeys all day
- enable start-on-boot for always-available overlays

## Troubleshooting

### NerveDeck does not start

- Confirm Windows 10+ is being used.
- Install or repair WebView2.
- If building from source, verify Rust, Node.js, and Tauri prerequisites.

### Hotkey does nothing

- Confirm the overlay has a recorded keybind.
- Make sure NerveDeck is still running in the tray/background.
- Check for another app intercepting the same hotkey.

### Plugin actions do not appear

- Confirm the plugin is installed.
- Check the Plugins drawer.
- Restart the plugin if it is persistent.
- Re-run setup if the plugin requires credentials.

### Deck remote cannot connect

- Confirm NerveDeck is running on the desktop machine.
- Confirm both devices are on the same LAN, or on a VPN they share (Tailscale, ZeroTier, Hamachi, …).
- Windows: if it works on Wi-Fi but not over a VPN, allow NerveDeck through Windows Defender Firewall for the network profile the VPN's adapter uses (often Public).
- Approve the device request from NerveDeck.
- Check local firewall/network rules if the page loads but the socket fails.

## Development notes

NerveDeck is split into clear layers:

- **React + Vite** for configuration, overlay rendering, and the web remote
- **Tauri** for the desktop shell and window lifecycle
- **Rust backend** for execution, control gateways, plugin runtime, persistence, and OS integration
- **nervedeck-core** for config I/O, plugin registry, and action execution
- **nervedeck-input** for Windows hotkey/raw-input handling

## Use cases

NerveDeck works well for:

- app launchers
- developer automation menus
- stream and production controls
- per-game radial control schemes
- communication shortcuts
- device or home-automation command surfaces

## Contributing, security and support

See [CONTRIBUTING](https://github.com/NerveDeck/.github/blob/master/CONTRIBUTING.md) (contributions need the
[CLA](https://github.com/NerveDeck/.github/blob/master/CLA.md)),
[SECURITY](https://github.com/NerveDeck/.github/blob/master/SECURITY.md) (report vulnerabilities privately) and
[SUPPORT](https://github.com/NerveDeck/.github/blob/master/SUPPORT.md). How the local APIs are protected is in
[docs/LOCAL_APIS_THREAT_MODEL.md](docs/LOCAL_APIS_THREAT_MODEL.md).

## License

NerveDeck is free software under the GNU Affero General Public License, version 3 or later: see
[LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Third-party code is listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

"NerveDeck" and its logo are trademarks, see
[TRADEMARKS](https://github.com/NerveDeck/.github/blob/master/TRADEMARKS.md). "Stream Deck" is a trademark of
Elgato (Corsair); NerveDeck is not affiliated with Elgato.
