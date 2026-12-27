#!/usr/bin/env python3
"""The desktop's file dialogs, without the dialog: each is answered with the path in $E2E/pick, or closed when there is
none. What was asked for goes to $E2E/portal.jsonl."""
import json
import os

from gi.repository import Gio, GLib

E2E = os.environ["E2E"]
DIALOGS = Gio.DBusNodeInfo.new_for_xml("""<node><interface name="org.freedesktop.portal.FileChooser">
  <method name="OpenFile"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <method name="SaveFile"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <property name="version" type="u" access="read"/>
</interface></node>""").interfaces[0]


def note(what, **more):
    with open(f"{E2E}/portal.jsonl", "a") as file:
        file.write(json.dumps({"what": what, **more}) + "\n")


def called(bus, sender, _path, _interface, method, args, call):
    _parent, title, options = args.unpack()
    request = f"/org/freedesktop/portal/desktop/request/{sender[1:].replace('.', '_')}/{options['handle_token']}"
    call.return_value(GLib.Variant("(o)", (request,)))
    path = open(f"{E2E}/pick").read().strip()
    note(method, title=title, name=options.get("current_name"))
    picked = {"uris": GLib.Variant("as", [GLib.filename_to_uri(path)])} if path else {}
    answer = GLib.Variant("(ua{sv})", (0 if path else 1, picked))
    bus.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response", answer)


def ready(bus, _name):
    bus.register_object("/org/freedesktop/portal/desktop", DIALOGS, called, lambda *_: GLib.Variant("u", 4), None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.portal.Desktop", Gio.BusNameOwnerFlags.NONE, ready, lambda *_: note("ready"), None)
GLib.MainLoop().run()
