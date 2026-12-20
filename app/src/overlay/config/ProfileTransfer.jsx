// Sharing and backing up overlay or deck profiles. The backend shows the file dialogs and does the work (cmd_profiles.rs,
// nervedeck_core::profile_io):
//   - Share (toolbar): the open profile, as one file.
//   - Import (the sidebar's New menu) and Load (Settings): add a file's profiles, never
//     replacing any. They land on the file's own page (overlay or deck).
//   - Backup (Settings): every profile of the page, as one file.
// Every file lists the plugins its profiles use; an import names the ones this PC lacks (the user
// installs them from Plugins: nothing is fetched on its own).
import { KnobLoader } from "@/components/KnobLoader";
import { useState } from "react";
import { Download, Upload } from "lucide-react";
import { Button } from "@/components/ui/button";
import { SettingsGroup, SettingsRow } from "@/components/app-ui";
import { strings } from "@/lib/i18n";
import { api } from "@/lib/tauri";
import { toast } from "@/lib/notifyToast";
import { useOverlayEditor } from "./store";
import { userError } from "@/lib/userError";

/// "overlay" or "deck" for an editor's model.
export const kindOf = (model) => (model?.itemsKey === "slices" ? "deck" : "overlay");

/// What an import did, as one line for the toast. `here`: the page it started from.
export function importSummary(report, here = report.kind) {
  const t = strings.profileTransfer;
  const parts = [report.imported.length === 1
    ? t.imported_one.replace("{name}", report.imported[0])
    : t.imported_many.replace("{n}", String(report.imported.length))];
  if (report.kind && report.kind !== here) parts.push(t.added_to.replace("{kind}", t[`kind_${report.kind}`]));
  if (report.keybinds_dropped?.length) parts.push(t.keybinds_dropped.replace("{names}", report.keybinds_dropped.join(", ")));
  if (report.links_cleared) parts.push(t.links_cleared.replace("{n}", String(report.links_cleared)));
  const missing = (report.plugins ?? []).map((p) => p.name || p.id);
  if (missing.length) parts.push(t.needs_plugins.replace("{names}", missing.join(", ")));
  return parts.join(" ");
}

/// Share one profile: `flush` saves pending edits first.
export async function shareProfile(kind, profileId, flush) {
  try {
    await flush?.();
    const path = await api.exportProfiles(kind, profileId);
    if (path) toast.success(strings.profileTransfer.shared.replace("{path}", path));
  } catch (e) {
    toast.error(userError(e));
  }
}

/// Import (sidebar), Load and Backup (Settings) for the open editor's kind.
/// Must sit inside that editor's OverlayEditorProvider.
export function useProfileTransfer() {
  const { model, reloadIndex } = useOverlayEditor();
  const [busy, setBusy] = useState(false);
  const kind = kindOf(model);
  // `busy` is false, or which one is running ("import", "backup"), for the spinner on that button.
  const run = async (what, fn) => {
    if (busy) return;
    setBusy(what);
    try {
      await fn();
    } catch (e) {
      toast.error(userError(e));
    } finally {
      setBusy(false);
    }
  };
  const importFile = () => run("import", async () => {
    const report = await api.importProfiles(kind);
    if (!report) return;
    if (report.kind === kind) await reloadIndex();
    // Missing plugins are named in the message; the user installs them from Plugins.
    (report.plugins?.length ? toast.info : toast.success)(importSummary(report, kind));
  });
  const backup = () => run("backup", async () => {
    const path = await api.exportProfiles(kind, null);
    if (path) toast.success(strings.profileTransfer.backed_up.replace("{path}", path));
  });
  return { kind, busy, importFile, backup };
}

/// The Settings pages' Load and Backup rows.
export function ProfileTransferGroup() {
  const { kind, busy, importFile, backup } = useProfileTransfer();
  const t = strings.profileTransfer;
  const k = t[`kind_${kind}`];
  return (
    <SettingsGroup title={t.title}>
      <SettingsRow label={t.load} hint={t.load_hint.replace("{kind}", k)}>
        <Button variant="outline" size="sm" disabled={!!busy} onClick={importFile}>{busy === "import" ? <KnobLoader size={16} /> : <Download />} {t.load_button}</Button>
      </SettingsRow>
      <SettingsRow label={t.backup} hint={t.backup_hint.replace("{kind}", k)}>
        <Button variant="outline" size="sm" disabled={!!busy} onClick={backup}>{busy === "backup" ? <KnobLoader size={16} /> : <Upload />} {t.backup_button}</Button>
      </SettingsRow>
    </SettingsGroup>
  );
}
