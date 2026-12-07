# Bildlieferung prüfen und reparieren

Zu einer Lieferung speichert das Werkzeug auf Wunsch eine Prüfliste. Sie verbindet jede belegte Exportvariante mit der Quelldatei oder dem ZIP-Eintrag, dem SHA-256 der Quelle, einer Prüfsumme über die wirksamen Ausgabeeinstellungen, der Version des Bildkerns, dem relativen Zielpfad und der SHA-256-Prüfsumme der geschriebenen Bytes. Eine Größenregel kann eine Variante auch bewusst auslassen. Zur Prüfung werden der ursprüngliche Zielordner, seine Prüfliste, die Originalquellen und das aktuell gewünschte Rezept benötigt. So lässt sich eine Lieferung auch nach einem Neustart überprüfen.

## In der Windows-App

1. Quellen, Rezept und Zielordner wählen. **Lieferprüfung → Prüfliste beim Export speichern** aktivieren und exportieren. Die Originalaktion muss **Behalten** sein. Eine vorhandene Prüfliste schützt die App vor Überschreiben.
2. Für die spätere Prüfung dieselben Quellen, den Zielordner und das aktuell gewünschte Rezept auswählen. Unter **Lieferprüfung → Lieferung prüfen** den Reparaturplan öffnen. Die Vorschau führt die relativen Dateinamen und die Aktion je Variante auf.
3. Den Plan ansehen. Mit **Dateien neu erzeugen** die betroffenen Varianten freigeben. Änderungen zwischen Prüfung und Ausführung erfordern eine erneute Prüfung. Nach dem Lauf zeigt die App auch, ob eine mit dem neuen Rezept erzeugte Ausgabe bereits bytegleich am Ziel lag.

| Zustand | Bedeutung und Verhalten |
| --- | --- |
| Gültig | Ausgabebytes, Quelle und wirksame Rezeptvariante stimmen mit der Prüfliste überein. Die Datei bleibt erhalten. |
| Datei fehlt | Das aktuelle Rezept erwartet eine Ausgabe an einem freien Zielpfad. Die Reparatur erzeugt sie. |
| Beschädigt oder verändert | Die Ausgabe gehört zur Lieferung und ihre Bytes weichen vom gespeicherten SHA-256 ab. Die Prüfung erkennt auch ein lesbares, nachträglich ausgetauschtes Bild. |
| Veraltet | Die Datei gehört zur Lieferung. Quelle, wirksame Rezeptvariante oder Version des Bildkerns haben sich geändert. Die Reparatur verwendet den aktuellen Stand. Bei bytegleichem Ergebnis genügt ein aktualisierter Prüfnachweis. |
| Belegt, außerhalb der Prüfliste | Eine vorhandene Datei besitzt keinen Ausgabenachweis dieser Lieferung. Sie bleibt erhalten. |
| Im aktuellen Auftrag entfallen | Eine früher gelieferte Variante hat im aktuellen Plan keinen Zielpfad mehr. Ihre vorhandene Datei bleibt erhalten. |
| Bewusst ausgelassen | Eine dokumentierte Größenregel sieht hier keine Datei vor. |

## CLI

Beispiel für PowerShell 7. Der erste Export schreibt die Prüfliste. Die nächsten beiden Befehle können in einer späteren Sitzung mit einem geänderten Rezept ausgeführt werden. Für ZIP-Quellen den Archivpfad als `--input` angeben.

```powershell
compression-tool run --recipe rezept.json --input Quellen --output Lieferung --manifest Lieferung/bildlieferung.json
compression-tool delivery check --recipe rezept.json --input Quellen --output Lieferung | Set-Content -Encoding utf8NoBOM reparaturplan.json
compression-tool delivery repair --recipe rezept.json --input Quellen --output Lieferung --approved-plan reparaturplan.json
```

## MCP im Icon-Katalog

Der Server meldet die beiden verfügbaren `delivery_modes` über `get_capabilities`. Die vorhandenen Freigaben für Quell- und Zielordner gelten auch für die Lieferprüfung.

- Beim ersten `plan_job` zusätzlich `"delivery_mode": "record"` angeben und den Export mit `run_job` starten. Der Abschluss meldet den relativen Pfad der Prüfliste unter `delivery_manifest`. Ein Schreibfehler wird im Auftragsstatus und im Bericht ausgewiesen.
- Für die Prüfung `plan_job` mit `"delivery_mode": "check"`, aktuellem Rezept, denselben Quellen und demselben Ziel aufrufen. Die Antwort enthält die Anzahl je Zustand, die Anzahl der Reparaturkandidaten, die erste Seite und eine neue `plan_id`. Mit `get_delivery_page` und `next_offset` die weiteren Seiten lesen.
- Die geprüfte `plan_id` erst nach Freigabe an `run_job` übergeben. Anschließend wie beim Export `get_job_status` und `get_report` verwenden. Ein neuer Prüfauftrag bestätigt den aktuellen Zustand.

## Abnahme mit 16 Dateien

Der Test entfernt eine Datei, verändert die Bytes einer zweiten und ändert die Einstellungen für genau eine weitere Ausgabe. SHA-256 und Änderungszeit der übrigen 13 Dateien werden vor und nach der Reparatur verglichen. Die CLI-Abnahme vergleicht alle 16 Ergebnisse außerdem mit einem frischen vollständigen Export und prüft einen inzwischen veralteten Reparaturplan. Die MCP-Abnahme öffnet für die Prüfung eine neue Sitzung und liest einen Ausschnitt der Planliste. Ordner und ZIP werden getrennt geprüft. [CLI-Abnahme](../tests/integration/lieferpruefung.py) · [MCP-Abnahme](../tests/integration/delivery_mcp.py)
