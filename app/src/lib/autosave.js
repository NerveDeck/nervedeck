/// Debounced saving of one document that is edited in place. An edit is never dropped: a failed
/// save keeps the document dirty, so the next `flush` tries again, and saves never overlap, so an
/// older one can't land after a newer one.
///
///   save(doc) → Promise    writes it (the document is read when this is called)
///   onStatus(status, error?)   "dirty" | "saving" | "saved"; `error` after a failed save
///   onSaved(doc, snapshot) → Promise   after a save; `snapshot` is the JSON that was written
export function createAutosave({ save, onStatus, onSaved, delay }) {
  let doc = null;
  let dirty = false;
  let timer = null;
  let running = null;

  const run = async () => {
    const target = doc;
    const snapshot = JSON.stringify(target);
    dirty = false;
    onStatus("saving");
    try {
      await save(target);
      await onSaved?.(target, snapshot);
    } catch (e) {
      // Only this document's: one opened meanwhile has nothing unsaved.
      if (doc === target) { dirty = true; onStatus("dirty", e); }
      return false;
    }
    // Edited while it was being written: that edit's own save is still to come.
    if (doc === target) onStatus(dirty ? "dirty" : "saved");
    return true;
  };

  /// Save now what is unsaved. False: it couldn't be, and is still held here.
  const flush = async () => {
    clearTimeout(timer);
    timer = null;
    while (running) await running;
    if (!doc || !dirty) return true;
    running = run();
    try { return await running; } finally { running = null; }
  };

  return {
    flush,
    /// The document changed: save it after a short pause.
    touch() {
      dirty = true;
      onStatus("dirty");
      clearTimeout(timer);
      timer = setTimeout(flush, delay);
    },
    /// Edit another document from here on. Flush first; what is unsaved is dropped.
    open(next) {
      clearTimeout(timer);
      timer = null;
      doc = next;
      dirty = false;
      onStatus("saved");
    },
    isDirty: () => dirty,
  };
}
