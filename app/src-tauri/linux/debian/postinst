#!/bin/sh
# Apply the udev rules now, so overlay keybinds and key actions work without a
# reboot (logind applies the uaccess ACL to the active session).
modprobe uinput 2>/dev/null || true
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules 2>/dev/null || true
    udevadm trigger --subsystem-match=input 2>/dev/null || true
    udevadm trigger --subsystem-match=misc --sysname-match=uinput 2>/dev/null || true
fi
exit 0
