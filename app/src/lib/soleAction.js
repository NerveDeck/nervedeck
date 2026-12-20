// "Open the action directly": an overlay profile whose only item is a dial can open straight into
// that dial, so the user doesn't have to open the profile and then the dial. The profile stores
// `open_action: true`; it only takes effect while the profile still qualifies.

/// The overlay profile's only item when it is a dial, else null.
export function overlaySoleAction(profile) {
  const items = profile?.items ?? [];
  return items.length === 1 && items[0]?.kind?.type === "dial" ? items[0] : null;
}

/// The item an overlay profile opens into, when it asks to and still qualifies.
export const overlayOpenedAction = (profile) => (profile?.open_action ? overlaySoleAction(profile) : null);
