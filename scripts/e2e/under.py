#!/usr/bin/env python3
"""The app a menu is opened over, for scripts/e2e: a window over the whole screen that writes down what
reaches it (E2E/under.jsonl): `click`, `wheel`, `key` and `focus`. `--fullscreen` makes it a game's."""
import json, os, sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk

out = open(os.path.join(os.environ["E2E"], "under.jsonl"), "a", buffering=1)


def note(what, **more):
    out.write(json.dumps({"what": what, **more}) + "\n")


css = Gtk.CssProvider()
css.load_from_data(b"window { background: linear-gradient(120deg, #e8edf5, #7d93b8 60%, #3c4a63); }")
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
w = Gtk.Window(title="Under")
w.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK | Gdk.EventMask.SCROLL_MASK)
w.connect("button-press-event", lambda _, e: note("press", button=e.button))
w.connect("button-release-event", lambda _, e: note("release", button=e.button))
w.connect("scroll-event", lambda _, e: note("wheel"))
w.connect("key-press-event", lambda _, e: note("key", name=Gdk.keyval_name(e.keyval)))
w.connect("focus-in-event", lambda *_: note("focus", on=True))
w.connect("focus-out-event", lambda *_: note("focus", on=False))
(w.fullscreen if "--fullscreen" in sys.argv else w.maximize)()
w.show_all()
GLib.timeout_add_seconds(50, Gtk.main_quit)
Gtk.main()
