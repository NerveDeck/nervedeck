// A dial slot's layout switch, for the item dock's header. A slot is a container like a folder:
// its actions are tiles of its own canvas (a stack's four dials, a wheel's eight tiles, a
// trigger's left / press / right), each with its own icon, label and config (see ./dialSlot.js).
import { strings } from "@/lib/i18n";
import { ButtonGroup, Row } from "@/overlay/config/form";
import { DIAL_LAYOUTS, ensureSlotCells, setLayout } from "./dialSlot";

export function DialLayoutSwitch({ item, commit }) {
  const kind = item.kind;
  kind.layout ??= "single";
  ensureSlotCells(kind);
  const s = strings.deck.dial_slot;
  return (
    <Row label={s.layout_label} hint={s[`hint_${kind.layout}`]}>
      <ButtonGroup label={s.layout_label} value={kind.layout} onChange={(l) => commit(() => setLayout(kind, l))}
        options={DIAL_LAYOUTS.map((l) => [l, s[`layout_${l}`]])} />
    </Row>
  );
}
