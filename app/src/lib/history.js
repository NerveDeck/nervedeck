/// Snapshot undo/redo stack over serialized config strings.
/// `record(snap)` is idempotent: an unchanged snapshot is ignored, so callers
/// can record on every (debounced) change and typing bursts coalesce for free.
export function createHistory(cap = 100) {
  let current = null;
  const undos = [];
  const redos = [];
  return {
    record(snap) {
      if (snap === current) return;
      if (current !== null) {
        undos.push(current);
        if (undos.length > cap) undos.shift();
        redos.length = 0;
      }
      current = snap;
    },
    undo() {
      if (!undos.length) return null;
      redos.push(current);
      return (current = undos.pop());
    },
    redo() {
      if (!redos.length) return null;
      undos.push(current);
      return (current = redos.pop());
    },
    canUndo: () => undos.length > 0,
    canRedo: () => redos.length > 0,
  };
}
