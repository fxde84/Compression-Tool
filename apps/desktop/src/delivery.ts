import { invoke } from "@tauri-apps/api/core";
import "./delivery.css";

const descriptions = {
  valid: "Gültig",
  missing: "Datei fehlt",
  damaged: "Datei beschädigt oder verändert",
  outdated: "Veraltet · Quelle oder Exporteinstellungen geändert",
  untracked: "Belegt · außerhalb der Prüfliste",
  obsolete: "Im aktuellen Auftrag entfallen",
  omitted: "Bewusst ausgelassen",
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
    summary.textContent = "Abbruch angefordert …";
    try {
      await invoke("cancel");
    } catch (error) {
      cancel.disabled = false;
      summary.textContent = String(error);
    }
  };
  dialog.addEventListener("cancel", event => { if (checking) event.preventDefault(); });

  return async function review(id: number, invalidateExport: () => void) {
    rows.replaceChildren();
    manifest.textContent = "";
    table.hidden = true;
    apply.hidden = true;
    apply.onclick = null;
    summary.textContent = "Dateien und Prüfliste werden verglichen …";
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
        row.insertCell().textContent = repair ? "Neu erzeugen" : "Beibehalten";
      }
      rows.replaceChildren(body);
      table.hidden = !check.entries.length;
      summary.textContent = `${check.entries.length} Einträge geprüft · ${affected ? affected + " zur Reparatur" : "Keine Reparatur erforderlich"}`;
      if (affected) {
        apply.textContent = affected === 1 ? "1 Datei neu erzeugen" : `${affected} Dateien neu erzeugen`;
        apply.hidden = false;
        apply.onclick = async () => {
          busy(true);
          apply.hidden = true;
          cancel.hidden = false;
          cancel.disabled = false;
          summary.textContent = "Reparatur läuft …";
          try {
            const result = await invoke<RepairResult>("repair_delivery", { id });
            const completed = new Map<string, string>([
              ...result.written.map(path => [path, "Neu erzeugt"] as const),
              ...result.reverified.map(path => [path, "Bytegleich bestätigt"] as const),
              ...result.omitted.map(path => [path, "Bewusst ausgelassen"] as const),
            ]);
            for (const row of rows.rows) {
              const action = completed.get(row.cells[0].textContent || "");
              if (action) {
                row.cells[1].textContent = action === "Bewusst ausgelassen" ? action : "Gültig";
                row.cells[2].textContent = action;
              }
            }
            const n = result.written.length;
            const parts = [`${n} ${n === 1 ? "Datei neu erzeugt" : "Dateien neu erzeugt"}`];
            if (result.reverified.length) parts.push(`${result.reverified.length} bytegleich bestätigt`);
            if (result.omitted.length) parts.push(`${result.omitted.length} bewusst ausgelassen`);
            parts.push("Prüfliste aktualisiert.");
            summary.textContent = parts.join(" · ");
          } catch (error) {
            summary.textContent = "Reparatur abgebrochen. " + String(error);
          } finally {
            cancel.hidden = true;
            invalidateExport();
            busy(false);
            close.focus();
          }
        };
      }
    } catch (error) {
      summary.textContent = "Lieferprüfung fehlgeschlagen. " + String(error);
    } finally {
      busy(false);
    }
    await closed;
  };
}
