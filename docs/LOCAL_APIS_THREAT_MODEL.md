# Threat model: NerveDeck's local APIs

Covers the **companion hub** (`crates/nervedeck-host/src/companion_hub.rs`) and the **external control
API** (`crates/nervedeck-host/src/control_api.rs`), both built. Written 2026-11-16. The LAN control gateway
(`control_gateway.rs`) has its own approval flow and is out of scope here.

## What is worth protecting

1. **Acting as the user.** A plugin can type keys (`send_keys`), open a menu and drive apps
   (OBS, Photoshop, the browser). Whoever can make a plugin act can do those things.
2. **What companions see.** A companion relays app state to its plugin (the current tool, the
   open document, browser tabs). Another program must not read that stream.
3. **The user's attention.** `notify` and `open_overlay` put things on screen; spam is a nuisance and
   can be used to trick the user.

## Who might attack, and from where

| Actor | Can | Out of scope? |
|---|---|---|
| A **web page** in the user's browser | open WebSockets and `fetch` to `127.0.0.1`, set any path; can't set `Origin` or `Host` freely; can use DNS rebinding to make `Host` its own domain | No: the main one |
| **Another local user** on a shared machine | connect to loopback ports; can't read this user's files | No |
| A **program running as this user** | read this user's files, connect to loopback, inject into other processes | **Yes, mostly.** It can already type, read the screen and the user's files. We only avoid handing it more than it has (e.g. no secrets in world-readable places). |
| A **malicious plugin** | everything a program running as the user can | Yes (registry review and signing, plan F) |
| The **LAN** | nothing: both APIs bind loopback only | n/a |

## Companion hub

Entry point: `ws://127.0.0.1:<32150–32154>/companion`. Frames and fields:
`nervedeck-protocol/src/companion.rs`.

| Threat | Mitigation | Test |
|---|---|---|
| A web page connects and drives a plugin | An `Origin` must be a browser-extension origin (`chrome-extension://`, `moz-extension://`, `safari-web-extension://`); any other `Origin`, `null` included, gets `403` before the upgrade. Browsers always send `Origin` on WebSockets, so a page can't leave it out. | `headers_refuse_web_pages_and_foreign_hosts`, `end_to_end_over_a_websocket` |
| DNS rebinding (`evil.example` resolving to `127.0.0.1`) | `Host` must be `127.0.0.1`, `localhost` or `[::1]` on the hub's own port | same |
| Another local user connects | Native companions (no `Origin`) must send the token from `companion-hub.json`, which is mode `0600` on macOS/Linux and in the user's profile folder on Windows. A wrong token is refused even from an extension origin. | `hello_is_admitted_…`, `the_discovery_file_is_private` |
| A companion talks to a plugin that didn't ask for it | The named plugin must be running **and** subscribed to `companion_connected` | `hello_is_admitted_…` |
| Plugin A reads plugin B's companion | Links belong to the plugin named in `hello`; `companion_request`/`companion_links` only see the caller's links; a `response` only answers a request sent to that same link | `a_plugin_cannot_reach_…` |
| Resource exhaustion | 1 MiB frame cap, 5 s to say `hello`, silent links dropped after 75 s, 16 links per plugin, request timeout capped at 30 s | partly (`…_rate_limited`, timeouts) |
| A stale socket answering after a reconnect | A reconnect with the same instance replaces the link; the old socket's pending requests fail | `links_are_per_plugin_replaced_…` |

**Residual risks (accepted, documented):**

- *A local program can pose as a browser extension.* It can send any `Origin` header, so the
  extension exemption from the token is only as strong as today's browser companion (which
  checks the same thing). Such a program already runs as the user (see the table above). A
  per-extension pairing step (user approves once, token stored by the extension) would close
  this; it needs UI and is planned with the Photoshop companion, whose UXP panel can't read files
  either.
- *Another local user on Windows*: relies on the profile folder's default ACL. Not verified on a
  machine with roaming profiles.
- The token is rewritten on every start; a companion re-reads the file when it reconnects.

## `notify` and `open_overlay` (plugin host calls)

| Threat | Mitigation |
|---|---|
| Toast spam | 5 per plugin per 10 s, then dropped and logged; 200 characters max |
| A toast pretending to be NerveDeck | Prefixed with the plugin's name |
| A menu opened in a loop | One `open_overlay` per plugin every 3 s; unknown profiles refused; nothing happens before setup/licensing |

## Devices on demand (a plugin that draws a menu)

The host passes keys to a plugin while its menu is open (`on_demand.rs`, `menu.rs`).

| Threat | Mitigation | Test |
|---|---|---|
| A plugin reads what the user types | Only the menu's keys are passed on (1 to 8, arrows, Enter, Esc, Backspace, modifiers), and only between a summon and its end. Anything else goes to the app in front as always | `only_the_menus_keys_are_reported_and_hidden` |
| A plugin that hangs or crashes keeps the keyboard | Ending an opening releases the keys first, whoever ends it; Esc is handled by the host; no answer within 1.5 s ends it and restarts the plugin | the tests of `on_demand.rs` |
| A plugin runs something the user did not choose | A choice names a slot of the open profile, and only the opening that is on now is heard. It can run what the user placed there, as any device plugin can | `late_messages_do_not_reach_the_next_opening` |

## Plugins' settings pages (browser)

A plugin's settings page that the window can't draw itself opens in the browser, at
`http://127.0.0.1:<port>/pi/<token>/<file>` (`plugin_runtime.rs`, `settings_page`). The page then connects to
the same port's WebSocket with `registerPropertyInspector` and the token. It can change the action's settings and
the plugin's global ones, and send the plugin anything its page could (`sendToPlugin`, which includes `setSecret`).
Pages made with the shared `pi.js` (all first-party ones) are drawn by the window instead and never get an address
(`nervedeck-pi`, `plugin_runtime/forms.rs`).

| Threat | Mitigation | Test |
|---|---|---|
| A web page guesses an address | The token is 96 random bits, made by the OS; a wrong one gets `404` | `settings_page_is_served_and_relayed` |
| DNS rebinding | `Host` must be `127.0.0.1` or `localhost` on the port | same |
| A page reads files beside the plugin | Only plain paths inside the plugin's own folder are served | same |
| An address that was opened once, then copied, logged or left in the browser's history, works for ever | A session works while one of its pages is connected, and for 3 minutes after the last one closed (or after it was made, if none ever connected). Then its address gets `404` and the session is gone | same |

**Residual risks:** while a page is open, or within those 3 minutes, a program that learns the address (from the
browser's history, say) can open the same page. Such a program already runs as the user. The token is not bound to
the browser that opened it.

## External control API

Entry point: `<runtime dir>/nervedeck/control.sock` (macOS/Linux) or
`\\.\pipe\nervedeck-control-<user>` (Windows); lines: `nervedeck-protocol/src/control.rs`.

| Threat | Mitigation | Test |
|---|---|---|
| A web page drives NerveDeck | No TCP at all: browsers can't open Unix sockets or named pipes | n/a |
| Another local user connects | Socket `0600` in a `0700` folder (`$XDG_RUNTIME_DIR` on Linux, the per-user `$TMPDIR` on macOS); the pipe refuses remote clients; **and** every connection must send the token from `control-token` (`0600`, new on every start), which covers the Windows pipe's default DACL | `the_unix_socket_and_token_file_are_private`, `the_token_is_required` |
| On by surprise | Off unless `controlApi.enabled` is `true` in settings (Settings > Automation > Local control API). Turning it off while running refuses new connections and every further request | `off_unless_enabled_in_settings`, `turning_it_off_refuses_connections_and_requests` |
| Arbitrary input (keys, scripts) | Allow-list: `open_overlay`, `close_overlay`, `run_item`, `list_profiles`, `list_plugins`, `list_items`, `subscribe`. `run_item` runs only what the user placed on a profile; nothing types keys directly. Only host events can be subscribed (no companion traffic) | `commands_run_and_answer`, `subscribed_events_reach_only_subscribers` |
| Spam / loops | `open_overlay` once per 3 s, `run_item` 10 per second (all clients), 64 KiB lines, 5 s to say `hello` | `run_item_is_rate_limited`, `a_huge_line_closes_the_connection` |
| No trace of what happened | Every command is logged with the client's name from `hello` | — |

| An AI assistant (MCP) presses things the user didn't mean, e.g. steered by text it read | `nervedeck-app mcp` (`mcp.rs`) says `hello.assistant`; such a connection lists, opens and runs only profiles the user opened to assistants (`"assistant": true`, the profile's "AI assistants" switch, off by default), and must name the profile for `open_overlay`. Tool descriptions tell the model to run only what the user asked for. Same allow-list and rate limits | `an_assistant_sees_and_runs_only_profiles_opened_to_it` |

Residual: a program running as the user can read the token and use the API. It could already act
as the user, so this adds nothing for it; the token only keeps *other users* out. Likewise the
assistant scope is a guard against a well-behaved assistant overreaching, not a boundary: an
assistant that can run shell commands could connect without `assistant`.
