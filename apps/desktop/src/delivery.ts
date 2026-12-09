import { diagnostic, t } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import "./delivery.css";

const descriptions = {
  valid: t("Gültig"),
  missing: t("Datei fehlt"),
  damaged: t("Datei beschädigt oder verändert"),
  outdated: t("Veraltet · Quelle oder Exporteinstellungen geändert"),
  untracked: t("Belegt · außerhalb der Prüfliste"),
  obsolete: t("Im aktuellen Auftrag entfallen"),
  omitted: t("Bewusst ausgelassen"),
} as const;
type Status = keyof typeof descriptions;
interface Entry { destination: string; status: Status }
interface Check { path: string; entries: Entry[] }
interface RepairResult { written: string[]; reverified: string[]; omitted: string[] }

export function createDeliveryReview() {
  const dialog = document.querySelector<HTMLDialogElement>("#delivery-review")!;
  const close = document.querySelector<HTMLButtonElement>("#delivery-close")!;
  const apply = document.querySelector<HTMLButtonElement>("#delivery-repair")!;
  const cancel = document.querySelector<HTMLButtonElement>("#delivery-cancel")!;
  const summary = document.getElementById("delivery-summary")!;
  const manifest = document.getElementById("delivery-path")!;
  const table = document.querySelector<HTMLTableElement>("#delivery-table")!;
  const rows = table.tBodies[0];
  let checking = false;

  function busy(value: boolean) {
    checking = value;
    close.disabled = value;
    dialog.setAttribute("aria-busy", String(value));
  }

  close.onclick = () => dialog.close();
  cancel.onclick = async () => {
    cancel.disabled = true;
    summary.textContent = t("Abbruch angefordert …");
    try {
      await invoke("cancel");
    } catch (error) {
      cancel.disabled = false;
      summary.textContent = diagnostic(error);
    }
  };
  dialog.addEventListener("cancel", event => { if (checking) event.preventDefault(); });

  return async function review(id: number, invalidateExport: () => void) {
    rows.replaceChildren();
    manifest.textContent = "";
    table.hidden = true;
    apply.hidden = true;
    apply.onclick = null;
    summary.textContent = t("Dateien und Prüfliste werden verglichen …");
    dialog.showModal();
    const closed = new Promise<void>(resolve => dialog.addEventListener("close", () => resolve(), { once: true }));
    busy(true);
    try {
      const check = await invoke<Check>("check_delivery", { id });
      manifest.textContent = check.path;
      const body = document.createDocumentFragment();
      let affected = 0;
      for (const entry of check.entries) {
        const row = body.appendChild(document.createElement("tr"));
        row.dataset.status = entry.status;
        const repair = ["missing", "damaged", "outdated"].includes(entry.status);
        if (repair) affected++;
        row.insertCell().textContent = entry.destination;
        row.insertCell().textContent = descriptions[entry.status];
        row.insertCell().textContent = repair ? t("Neu erzeugen") : t("Beibehalten");
      }
      rows.replaceChildren(body);
      table.hidden = !check.entries.length;
      const count = check.entries.length;
      const checked = count === 1 ? t("1 Eintrag geprüft") : t("{0} Einträge geprüft", count);
      summary.textContent = checked + " · " + (affected ? affected + t(" zur Reparatur") : t("Keine Reparatur erforderlich"));
      if (affected) {
        apply.textContent = affected === 1 ? t("1 Datei neu erzeugen") : t("{0} Dateien neu erzeugen", affected);
        apply.hidden = false;
        apply.onclick = async () => {
          busy(true);
          apply.hidden = true;
          cancel.hidden = false;
          cancel.disabled = false;
          summary.textContent = t("Reparatur läuft …");
          try {
            const result = await invoke<RepairResult>("repair_delivery", { id });
            const completed = new Map<string, string>([
              ...result.written.map(path => [path, t("Neu erzeugt")] as const),
              ...result.reverified.map(path => [path, t("Bytegleich bestätigt")] as const),
              ...result.omitted.map(path => [path, descriptions.omitted] as const),
            ]);
            const omitted = new Set(result.omitted);
            for (const row of rows.rows) {
              const path = row.cells[0].textContent || "";
              const action = completed.get(path);
              if (action) {
                row.cells[1].textContent = omitted.has(path) ? descriptions.omitted : descriptions.valid;
                row.cells[2].textContent = action;
              }
            }
            const n = result.written.length;
            const parts = [`${n} ${n === 1 ? t("Datei neu erzeugt") : t("Dateien neu erzeugt")}`];
            if (result.reverified.length) parts.push(t("{0} bytegleich bestätigt", result.reverified.length));
            if (result.omitted.length) parts.push(t("{0} bewusst ausgelassen", result.omitted.length));
            parts.push(t("Prüfliste aktualisiert."));
            summary.textContent = parts.join(" · ");
          } catch (error) {
            summary.textContent = t("Reparatur abgebrochen. ") + diagnostic(error);
          } finally {
            cancel.hidden = true;
            invalidateExport();
            busy(false);
            close.focus();
          }
        };
      }
    } catch (error) {
      summary.textContent = t("Lieferprüfung fehlgeschlagen. ") + diagnostic(error);
    } finally {
      busy(false);
    }
    await closed;
  };
}
