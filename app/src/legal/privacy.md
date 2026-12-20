# NerveDeck Privacy Note

_Version 2026-12-19_

NerveDeck has **no accounts, no telemetry, no analytics and no servers of its own**. Nobody runs a
NerveDeck service that sees your data.

## What the app reads but never sends

To detect your overlay trigger, NerveDeck listens to keyboard and mouse input system-wide. It **does not
record, store or send** that input; it only compares it with the trigger you chose. Profiles, settings,
plugins and logs stay in the NerveDeck data folder on your computer. "Copy diagnostics" only copies text for
you to paste where you choose.

## What the app connects to

- **Updates** (macOS and Linux): the app asks GitHub for the latest release of
  `NerveDeck/nervedeck` and downloads it from GitHub. On Windows, the Microsoft Store delivers updates.
- **Plugin and theme registry**: when you open those pages the app downloads the list from GitHub Pages
  (`nervedeck.github.io`) and the files from GitHub releases. The Stream Deck plugin catalogue comes from
  the OpenAction project (`openactionapi.github.io`).
- **Icon picker**: website icons are fetched through Google's favicon service, which sees the site's
  domain.
- **Phone deck**: the optional gateway serves the NerveDeck phone app over your own network. Your deck,
  presses and slider values travel only between your phone and your computer, encrypted, after you approve
  the phone once.
- **Plugins** talk to their own apps and services (OBS, YouTube and others) under those services' privacy
  policies, with credentials you enter. Secrets are kept in your computer's credential store.

GitHub, Google and the other services above see your IP address like for any download or web request.

## The NerveDeck phone app

The phone app has no account, purchases, ads, analytics or crash reporting. It talks to NerveDeck desktops
on your own network. The only internet requests it makes are to download themes you or your desktop picked,
from GitHub.

- **Local network**: the app looks for NerveDeck desktops on your network and connects to the ones you
  choose. Nothing leaves your network.
- **Device pairing**: the desktop asks you to approve the phone, by scanning its QR code or comparing a short
  code. Both keep each other's encryption keys so you don't have to approve again. Remove the phone in the
  desktop's Devices panel, or uninstall the app, to delete them.
- **Camera** (optional): only to read the pairing QR code; no picture is stored or sent.
- **Motion sensors** (optional): in Mouse mode with Gyro on, readings move the pointer and are never stored.
- **On the phone**: your desktops, keys, themes and settings are stored only in the app's own storage.
  Uninstalling the app deletes them.

## Questions

Open an issue at [github.com/NerveDeck/nervedeck/issues](https://github.com/NerveDeck/nervedeck/issues).
