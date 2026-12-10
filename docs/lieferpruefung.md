# Bildlieferung prüfen und reparieren

**Deutsch** · [English](en/delivery.md)

Mit einer Prüfliste kannst du einen früheren Bildexport erneut prüfen. Du siehst, welche Dateien fehlen, welche sich verändert haben und welche noch zum aktuellen Rezept passen. Eine Reparatur erzeugt nur die betroffenen Varianten neu.

Die Prüfliste `bildlieferung.json` ordnet den relativen Zielpfad jeder erfassten Ausgabe ihrer Quelldatei oder ihrem ZIP-Eintrag zu. Sie enthält SHA-256-Prüfsummen für die Quelle, die wirksamen Exporteinstellungen und die fertige Datei sowie die Version des Bildkerns. Sie dokumentiert auch Varianten, die eine Größenregel bewusst ausgelassen hat. Behalte für eine spätere Prüfung den ursprünglichen Zielordner, seine Prüfliste und die Originalquellen. Verwende beim Prüfen das Rezept, das jetzt gelten soll.

## In der Windows-App

1. Wähle im Reiter **Bilder** die Quellen, das Rezept und den Zielordner. Stelle die Originalaktion auf **Behalten**, aktiviere unter **Lieferprüfung** die Option **Prüfliste beim Export speichern** und exportiere. Verwende einen Zielordner ohne bestehende Prüfliste.
2. Wähle später dieselben Quellen und denselben Zielordner sowie das aktuell gewünschte Rezept. Klicke unter **Lieferprüfung** auf **Lieferung prüfen**. Die Vorschau zeigt je Variante den relativen Dateinamen und die geplante Aktion.
3. Prüfe den Plan. Über **Dateien neu erzeugen** gibst du die betroffenen Varianten frei. Falls sich Quellen oder Ziele inzwischen geändert haben, prüfe die Lieferung erneut. Erzeugt das aktuelle Rezept genau die bereits vorhandenen Bytes, aktualisiert die App den Prüfnachweis.

| Zustand | Bedeutung und Verhalten |
| --- | --- |
| Gültig | Dateiinhalt, Quelle und wirksame Rezeptvariante stimmen mit der Prüfliste überein. Die Datei bleibt erhalten. |
| Datei fehlt | Das aktuelle Rezept erwartet eine Ausgabe an einem freien Zielpfad. Die Reparatur erzeugt sie. |
| Beschädigt oder verändert | Die Ausgabe gehört zur Lieferung und ihre SHA-256-Prüfsumme weicht vom gespeicherten Wert ab. Die Prüfung erkennt auch ein lesbares, nachträglich ausgetauschtes Bild. |
| Veraltet | Die Datei gehört zur Lieferung. Quelle, wirksame Rezeptvariante oder Version des Bildkerns haben sich geändert. Die Reparatur verwendet den aktuellen Stand. Bei bytegleichem Ergebnis genügt ein aktualisierter Prüfnachweis. |
| Belegt, außerhalb der Prüfliste | Eine vorhandene Datei besitzt keinen Ausgabenachweis dieser Lieferung. Sie bleibt erhalten. |
| Im aktuellen Auftrag entfallen | Eine früher gelieferte Variante hat im aktuellen Plan keinen Zielpfad mehr. Ihre vorhandene Datei bleibt erhalten. |
| Bewusst ausgelassen | Eine dokumentierte Größenregel sieht hier keine Datei vor. |

## CLI

Beispiel für PowerShell 7. Ersetze `rezept.json`, `Quellen` und `Lieferung` durch dein Rezept, deinen Quellordner und deinen Zielordner. Der erste Export schreibt die Prüfliste in den Zielordner. Der zweite Befehl speichert den Reparaturplan. Lies `reparaturplan.json`, bevor du ihn mit dem dritten Befehl ausführst. Du kannst diese beiden Schritte auch in einer späteren Sitzung mit einem geänderten Rezept ausführen. Für ZIP-Quellen den Archivpfad als `--input` angeben.

```powershell
compression-tool run --recipe rezept.json --input Quellen --output Lieferung --manifest Lieferung/bildlieferung.json
compression-tool delivery check --recipe rezept.json --input Quellen --output Lieferung | Set-Content -Encoding utf8NoBOM reparaturplan.json
compression-tool delivery repair --recipe rezept.json --input Quellen --output Lieferung --approved-plan reparaturplan.json
```

## MCP im Icon-Katalog

Der Server meldet die beiden verfügbaren `delivery_modes` über `get_capabilities`. Die vorhandenen Freigaben für Quell- und Zielordner gelten auch für die Lieferprüfung.

- Beim ersten `plan_job` zusätzlich `"delivery_mode": "record"` angeben und den Export mit `run_job` starten. Der Abschluss meldet den relativen Pfad der Prüfliste unter `delivery_manifest`. Ein Schreibfehler wird im Auftragsstatus und im Bericht ausgewiesen.
- Für die Prüfung `plan_job` mit `"delivery_mode": "check"`, aktuellem Rezept, denselben Quellen und demselben Ziel aufrufen. Die Antwort enthält die Zähler je Zustand (`counts`), die Zahl der reparierbaren Varianten (`repairable`), die erste Seite (`entries`) und eine neue `plan_id`. Mit `get_delivery_page` und `next_offset` die weiteren Seiten lesen.
- Die geprüfte `plan_id` erst nach Freigabe an `run_job` übergeben. Anschließend wie beim Export `get_job_status` und `get_report` verwenden. Ein neuer Prüfauftrag bestätigt den aktuellen Zustand.

## Abnahme mit 16 Dateien

Der Test entfernt eine Datei, verändert die Bytes einer zweiten und ändert die Einstellungen für genau eine weitere Ausgabe. Der Test vergleicht die SHA-256-Prüfsumme und den Änderungszeitpunkt jeder der übrigen 13 Dateien vor und nach der Reparatur. Die CLI-Abnahme vergleicht alle 16 Ergebnisse außerdem mit einem frischen vollständigen Export und prüft einen inzwischen veralteten Reparaturplan. Die MCP-Abnahme öffnet für die Prüfung eine neue Sitzung und liest einen Ausschnitt der Planliste. Ordner und ZIP werden getrennt geprüft. [CLI-Abnahme](../tests/integration/lieferpruefung.py) · [MCP-Abnahme](../tests/integration/delivery_mcp.py)
