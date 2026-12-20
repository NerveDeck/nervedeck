// NerveDeck overlay profile → Kando menu tree.
//
//   folder  → submenu with its own items
//   dial    → submenu with no items: the engine draws it as one knob (dialface.js). The mouse
//             wheel turns it and the middle button presses it, like a hardware dial.
//   key / multi / link → final items

import { overlayOpenedAction } from "@/lib/soleAction";
import { fixFixedAngles } from "./math";
import { keyLabel, ringKeys } from "./quickkeys";

function toMenuItem(item, opts) {
  const kind = item.kind ?? {};
  const node = {
    type: "button",
    name: item.label || "",
    icon: item.icon ?? null,
    source: item,
  };
  if (item.angle != null) node.angle = item.angle;

  if (kind.type === "folder") {
    node.type = "submenu";
    node.children = toMenuItems(kind.items ?? [], opts);
  } else if (kind.type === "dial") {
    node.type = "submenu";
    node.dial = true;
    node.className = "dial-menu";
    node.children = [];
  }
  return node;
}

/// `opts.numberKeys` (default true): number the items without a key of their own.
export function toMenuItems(items, opts) {
  const nodes = items.map((item) => toMenuItem(item, opts));
  ringKeys(items, opts?.numberKeys !== false).forEach((vk, i) => {
    if (vk == null) return;
    nodes[i].quickKey = vk;
    nodes[i].keyLabel = keyLabel(vk);
  });
  fixFixedAngles(nodes);
  return nodes;
}

/// `opts.numberKeys`: see toMenuItems.
/// A profile that opens its only action directly (lib/soleAction.js) has that dial as its root:
/// it is what opens.
export function profileToRoot(profile, opts) {
  const sole = overlayOpenedAction(profile);
  if (sole) {
    const node = toMenuItem(sole, opts);
    // A root has no fixed angle of its own.
    delete node.angle;
    return { ...node, type: "root" };
  }
  return {
    type: "root",
    name: profile.name ?? "",
    icon: profile.icon ?? null,
    source: profile,
    children: toMenuItems(profile.items ?? [], opts),
  };
}

/// What a key or a dial shows now (its state's look, any live icon/name its plugin pushes, a dial's
/// bar and number) comes resolved from the backend (the host's processed overlay profile, the one
/// resolver every screen draws): `views` is item id → { icon, label, error, bar?, value_text? }.
const LIVE_KINDS = new Set(["key", "dial"]);
export function applyState(node, views) {
  const view = views?.[node.source?.id];
  if (!view || !LIVE_KINDS.has(node.source?.kind?.type)) return;
  node.icon = view.icon;
  node.name = view.label;
  if (!node.dial) return;
  node.bar = view.bar ?? null;
  node.valueText = view.value_text ?? "";
}

export function applyStates(node, views) {
  applyState(node, views);
  for (const child of node.children ?? []) applyStates(child, views);
  return node;
}

/** Every icon ref in a tree, for one batched resolve. */
export function collectIcons(node, out = new Set()) {
  if (node.icon) out.add(node.icon);
  for (const s of node.source?.kind?.states ?? []) if (s.icon) out.add(s.icon);
  for (const child of node.children ?? []) collectIcons(child, out);
  return out;
}

