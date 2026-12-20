// Built-in actions provided by NerveDeck out of the box.
// These are compiled natively (no external process).
//
// Per-OS: `platforms: ["windows"]` limits an action to those OSes (others
// never show it in a picker; existing slices still render). `overrides:
// { macos: {...}, linux: {...} }` replaces fields (label, inputs, …) on that OS. The
// backend compiles each id to the right OS command (native_compiler.rs).

import { IS_LINUX, IS_MAC } from "@/lib/platform.js";

const WINDOWS_KEYBIND_PRESETS = [
  { value: "ctrl c", label: "Copy (Ctrl+C)" },
  { value: "ctrl x", label: "Cut (Ctrl+X)" },
  { value: "ctrl v", label: "Paste (Ctrl+V)" },
  { value: "ctrl z", label: "Undo (Ctrl+Z)" },
  { value: "ctrl y", label: "Redo (Ctrl+Y)" },
  { value: "ctrl s", label: "Save (Ctrl+S)" },
  { value: "ctrl a", label: "Select All (Ctrl+A)" },
  { value: "ctrl f", label: "Find (Ctrl+F)" },
  { value: "ctrl n", label: "New (Ctrl+N)" },
  { value: "ctrl o", label: "Open (Ctrl+O)" },
  { value: "ctrl p", label: "Print (Ctrl+P)" },
  { value: "ctrl b", label: "Bold (Ctrl+B)" },
  { value: "ctrl i", label: "Italic (Ctrl+I)" },
  { value: "ctrl d", label: "Bookmark / Duplicate (Ctrl+D)" },
  { value: "ctrl t", label: "New Tab (Ctrl+T)" },
  { value: "ctrl shift t", label: "Reopen Tab (Ctrl+Shift+T)" },
  { value: "ctrl w", label: "Close Tab (Ctrl+W)" },
  { value: "ctrl r", label: "Refresh (Ctrl+R)" },
  { value: "ctrl l", label: "Address Bar (Ctrl+L)" },
  { value: "alt left", label: "Back (Alt+←)" },
  { value: "alt right", label: "Forward (Alt+→)" },
  { value: "alt f4", label: "Close Window (Alt+F4)" },
  { value: "f5", label: "Refresh (F5)" },
  { value: "f11", label: "Full Screen (F11)" },
  { value: "printscreen", label: "Screenshot (Print Screen)" },
  { value: "win shift s", label: "Snip & Sketch (Win+Shift+S)" },
  { value: "win v", label: "Clipboard History (Win+V)" },
  { value: "win e", label: "File Explorer (Win+E)" },
  { value: "win r", label: "Run Dialog (Win+R)" },
  { value: "win i", label: "Settings (Win+I)" },
  { value: "win d", label: "Show Desktop (Win+D)" },
  { value: "win tab", label: "Task View (Win+Tab)" },
  { value: "win a", label: "Action Center (Win+A)" },
  { value: "win x", label: "Quick Link Menu (Win+X)" },
  { value: "win h", label: "Voice Typing (Win+H)" },
  { value: "win p", label: "Project / Display (Win+P)" },
  { value: "win period", label: "Emoji Picker (Win+.)" },
  { value: "win space", label: "Switch Input Language (Win+Space)" },
  { value: "win l", label: "Lock Screen (Win+L)" },
];

// macOS: `cmd` is the Command key (the backend also accepts `win`/`meta`).
const MAC_KEYBIND_PRESETS = [
  { value: "cmd c", label: "Copy (⌘C)" },
  { value: "cmd x", label: "Cut (⌘X)" },
  { value: "cmd v", label: "Paste (⌘V)" },
  { value: "cmd z", label: "Undo (⌘Z)" },
  { value: "cmd shift z", label: "Redo (⇧⌘Z)" },
  { value: "cmd s", label: "Save (⌘S)" },
  { value: "cmd a", label: "Select All (⌘A)" },
  { value: "cmd f", label: "Find (⌘F)" },
  { value: "cmd n", label: "New (⌘N)" },
  { value: "cmd o", label: "Open (⌘O)" },
  { value: "cmd p", label: "Print (⌘P)" },
  { value: "cmd b", label: "Bold (⌘B)" },
  { value: "cmd i", label: "Italic (⌘I)" },
  { value: "cmd t", label: "New Tab (⌘T)" },
  { value: "cmd shift t", label: "Reopen Tab (⇧⌘T)" },
  { value: "cmd w", label: "Close Tab / Window (⌘W)" },
  { value: "cmd r", label: "Refresh (⌘R)" },
  { value: "cmd l", label: "Address Bar (⌘L)" },
  { value: "cmd lbracket", label: "Back (⌘[)" },
  { value: "cmd rbracket", label: "Forward (⌘])" },
  { value: "cmd q", label: "Quit App (⌘Q)" },
  { value: "cmd h", label: "Hide App (⌘H)" },
  { value: "cmd m", label: "Minimize (⌘M)" },
  { value: "ctrl cmd f", label: "Full Screen (⌃⌘F)" },
  { value: "cmd space", label: "Spotlight (⌘Space)" },
  { value: "cmd shift 3", label: "Screenshot Screen (⇧⌘3)" },
  { value: "cmd shift 4", label: "Screenshot Area (⇧⌘4)" },
  { value: "cmd shift 5", label: "Screenshot Toolbar (⇧⌘5)" },
  { value: "f11", label: "Show Desktop (F11)" },
  { value: "ctrl up", label: "Mission Control (⌃↑)" },
  { value: "ctrl down", label: "App Windows (⌃↓)" },
  { value: "ctrl cmd space", label: "Emoji Picker (⌃⌘Space)" },
  { value: "cmd alt esc", label: "Force Quit (⌥⌘Esc)" },
  { value: "ctrl cmd q", label: "Lock Screen (⌃⌘Q)" },
];

// Linux: app shortcuts are the Windows ones; desktop-wide shortcuts differ
// between GNOME, KDE and the tiling compositors, so only near-universal ones.
const LINUX_KEYBIND_PRESETS = [
  ...WINDOWS_KEYBIND_PRESETS.filter((p) => !p.value.startsWith("win") && p.value !== "printscreen"),
  { value: "alt tab", label: "Switch Windows (Alt+Tab)" },
  { value: "super", label: "Activities / App Menu (Super)" },
  { value: "printscreen", label: "Screenshot (Print Screen)" },
  { value: "ctrl alt t", label: "Terminal (Ctrl+Alt+T)" },
];

function keybindInputs(defaultPreset, presets) {
  return [
    { key: "preset", label: "Shortcut", type: "select", default: defaultPreset, options: [
      ...presets,
      { value: "__custom__", label: "Custom…" },
    ]},
    { key: "keys", label: "Custom keys", type: "keybind", showIf: { key: "preset", equals: "__custom__" } },
  ];
}

const KEYBIND_INPUTS = IS_MAC
  ? keybindInputs("cmd c", MAC_KEYBIND_PRESETS)
  : keybindInputs("ctrl c", IS_LINUX ? LINUX_KEYBIND_PRESETS : WINDOWS_KEYBIND_PRESETS);

export const NERVEDECK_ACTIONS_PLUGIN = {
  pluginId: "nervedeck-actions",
  pluginName: "NerveDeck Actions",
  pluginIcon: "rocket",
  setupRequired: false,
  setupInputs: [],
};

export const NERVEDECK_ACTIONS_LIST = [
  {
    id: "launch",
    label: "Launch App",
    icon: "rocket",
    type: "key",
    native: "launch",
    inputs: [
      { key: "path", label: "App", type: "combobox", source: "installed_apps",
        placeholder: IS_MAC ? "Pick an installed app or type a path to an .app or program"
                   : IS_LINUX ? "Pick an installed app or type a program or .desktop path"
                            : "Type an executable path or pick an installed app" },
      // Read-only preview of the picked app's "Start in" folder — filled in
      // by maybeAdoptAppCwd (SliceConfig.jsx) whenever `path` matches a known
      // installed app. Not user-editable: execution reads this same `cwd`
      // value, so it's shown here purely as a transparency/debugging aid.
      { key: "cwd", label: "Start in (working directory)", type: "readonly" },
      { key: "args", label: "Arguments (one per line)", type: "textarea", placeholders: true },
      { key: "focus_if_open", label: "Focus if already open", type: "checkbox" },
    ],
  },
  {
    id: "windows-settings",
    label: "Windows Settings",
    overrides: { macos: { label: "System Settings" }, linux: { label: "System Settings" } },
    icon: "settings",
    type: "key",
    native: "launch",
    inputs: null,
  },
  {
    id: "open-terminal",
    label: "Open Terminal",
    icon: "square-terminal",
    type: "key",
    native: "launch",
    inputs: null,
  },
  {
    id: "open-path",
    label: "Open File / Folder",
    icon: "folder-open",
    type: "key",
    native: "launch",
    inputs: [
      { key: "path", label: "Path", type: "text", placeholder: IS_MAC || IS_LINUX ? "~/Documents" : "C:\\Users\\me\\Documents" },
      { key: "isDirectory", label: "This is a directory", type: "checkbox" },
    ],
  },
  {
    id: "open-explorer",
    label: "Open Explorer (This PC)",
    overrides: { macos: { label: "Open Finder" }, linux: { label: "Open Files (Home)" } },
    icon: "folder-open",
    type: "key",
    native: "launch",
    inputs: null,
  },
  {
    id: "keybind",
    label: "Keyboard Shortcut",
    icon: "keyboard",
    type: "key",
    native: "sendkeys",
    inputs: KEYBIND_INPUTS,
  },
  { id: "play-pause", label: "Play / Pause", icon: "play", type: "key", native: "sendkeys", inputs: null },
  { id: "next-track", label: "Next Track", icon: "skip-forward", type: "key", native: "sendkeys", inputs: null },
  { id: "prev-track", label: "Previous Track", icon: "skip-back", type: "key", native: "sendkeys", inputs: null },
  {
    id: "seek-forward",
    // macOS 15.4+ doesn't let apps seek the system now-playing session.
    // Linux seeks the active MPRIS player.
    platforms: ["windows", "linux"],
    label: "Skip Ahead",
    icon: "skip-forward",
    type: "key",
    native: "media-seek",
    inputs: [
      { key: "preset", label: "Seconds", type: "select", default: "10", options: [
        { value: "5", label: "5 seconds" },
        { value: "10", label: "10 seconds" },
        { value: "15", label: "15 seconds" },
        { value: "30", label: "30 seconds" },
        { value: "60", label: "60 seconds" },
        { value: "__custom__", label: "Custom…" },
      ]},
      { key: "custom", label: "Custom seconds", type: "text", placeholder: "10", showIf: { key: "preset", equals: "__custom__" } },
    ],
  },
  {
    id: "seek-backward",
    platforms: ["windows", "linux"],
    label: "Skip Back",
    icon: "skip-back",
    type: "key",
    native: "media-seek",
    inputs: [
      { key: "preset", label: "Seconds", type: "select", default: "10", options: [
        { value: "5", label: "5 seconds" },
        { value: "10", label: "10 seconds" },
        { value: "15", label: "15 seconds" },
        { value: "30", label: "30 seconds" },
        { value: "60", label: "60 seconds" },
        { value: "__custom__", label: "Custom…" },
      ]},
      { key: "custom", label: "Custom seconds", type: "text", placeholder: "10", showIf: { key: "preset", equals: "__custom__" } },
    ],
  },
  { id: "vol-up", label: "Volume Up", icon: "volume-2", type: "key", native: "sendkeys", inputs: null },
  { id: "vol-down", label: "Volume Down", icon: "volume-1", type: "key", native: "sendkeys", inputs: null },
  { id: "mute", label: "Mute", icon: "volume-x", type: "key", native: "sendkeys", inputs: null },
  {
    // Left and right turn the volume down and up, a press mutes.
    id: "volume-dial",
    label: "Volume",
    icon: "volume-2",
    type: "dial",
    native: "volume-step",
    // The level it reports as its state: a hardware display draws it as a bar and a number.
    min: 0,
    max: 100,
    unit: "%",
    inputs: [
      { key: "step", label: "Percent per tick", type: "text", default: "2", placeholder: "2" },
    ],
  },
  {
    id: "run",
    label: "Run Command",
    icon: "square-terminal",
    type: "key",
    native: "run",
    inputs: [
      { key: "command", label: "Command", type: "text", placeholder: "echo {selection}", placeholders: true },
      { key: "visible", label: IS_MAC ? "Run in a Terminal window" : IS_LINUX ? "Run in a terminal window" : "Show console window", type: "checkbox" },
    ],
  },
  {
    id: "delay",
    label: "Delay",
    icon: "timer",
    type: "key",
    native: "delay",
    inputs: [
      { key: "ms", label: "Wait (milliseconds)", type: "text", default: "500", placeholder: "500" },
    ],
  },
  { id: "lock", label: "Lock", icon: "lock", type: "key", native: "run", inputs: null },
  { id: "sleep", label: "Sleep", icon: "moon-star", type: "key", native: "run", inputs: null },
  { id: "shutdown", label: "Shut Down", icon: "power", type: "key", native: "run", inputs: null },
  { id: "restart", label: "Restart", icon: "rotate-cw", type: "key", native: "run", inputs: null },
  { id: "signout", label: "Sign Out", icon: "log-out", type: "key", native: "run", inputs: null,
    overrides: { macos: { label: "Log Out" }, linux: { label: "Log Out" } } },
  { id: "empty-recycle", label: "Empty Recycle Bin", icon: "trash-2", type: "key", native: "run", inputs: null,
    overrides: { macos: { label: "Empty Trash" }, linux: { label: "Empty Trash" } } },
  { id: "screenshot", label: "Screenshot", icon: "camera", type: "key", native: "sendkeys", inputs: null },
  {
    id: "open-url",
    label: "Open URL",
    icon: "globe",
    type: "key",
    native: "run",
    inputs: [
      { key: "preset", label: "Site", type: "select", default: "https://www.google.com", options: [
        { value: "https://www.google.com", label: "Google" },
        { value: "https://github.com", label: "GitHub" },
        { value: "https://www.youtube.com", label: "YouTube" },
        { value: "__custom__", label: "Custom…" },
      ]},
      { key: "url", label: "Custom URL", type: "text", placeholder: "https://www.google.com/search?q={selection}", placeholders: true, showIf: { key: "preset", equals: "__custom__" } },
    ],
  },
  {
    id: "launch-shortcut",
    // .lnk / .url files are Windows shortcuts.
    platforms: ["windows"],
    label: "Launch Shortcut",
    icon: "link-2",
    type: "key",
    native: "launch-shortcut",
    inputs: [
      { key: "shortcut_path", label: "Shortcut file (.lnk or .url)", type: "file",
        placeholder: "C:\\Users\\me\\Desktop\\App.lnk" },
      // Read-only preview of what the shortcut resolves to (filled in after
      // picking/editing shortcut_path — see maybeAdoptShortcutIcon). Execution
      // always re-parses the shortcut file itself, so this is display-only.
      { key: "resolved_target", label: "Resolves to", type: "readonly" },
    ],
  },
];
