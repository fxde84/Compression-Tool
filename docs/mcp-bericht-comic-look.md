# MCP-Abschlussbericht bei 5.408 Ausgaben

**Deutsch** · [English](en/technical-notes.md#large-mcp-report-measurement)

Am 5. Dezember 2026 meldete der Icon-Katalog für `comic-look/gesamtstand-r001` einen abgeschlossenen Export (`completed`). Beim anschließenden Abruf des vollständigen Berichts brach die Verbindung mit `Transport closed` ab. Laut Lieferprüfung waren alle 5.408 PNGs vorhanden und geprüft.

Von der ursprünglichen Verbindung liegen weder die tatsächliche Antwortgröße noch die Standardfehlerausgabe oder der Exitcode des Servers vor. Der später gemeldete Windows-Fehler 5 trat beim Start eines neuen Prozesses auf, als dieser den freigegebenen Quellordner öffnen wollte.

## Messung über STDIO unter Windows

Der Vergleich verwendete zuerst die im Katalog konfigurierte EXE und dann die aktualisierte EXE. Beide verarbeiteten je 1.352 synthetische RGBA-PNGs aus einem temporären Quellordner. Pro Quelle entstanden vier Ausgaben. Ein Python-Client behielt jeweils dieselbe STDIO-Verbindung für Planung, Export, Abschlussbericht und erneuten Statusabruf. Er zählte die tatsächlich gelesenen Bytes der JSON-RPC-Antwort einschließlich Zeilenende und erfasste Stderr und Exitcode des Servers.

| Messwert | Bisherige EXE | Aktualisierte EXE |
|---|---:|---:|
| Abgeschlossene Ausgaben | 5.408 | 5.408 |
| Standardabruf `get_report` über STDIO | 11.714.298 Byte | 1.730 Byte |
| Kompaktes JSON in `structuredContent` | 5.450.129 Byte | 776 Byte |
| Zusätzlicher MCP-Textinhalt, als UTF-8 gemessen | 5.450.129 Byte | 776 Byte |
| Unmittelbar folgender Statusabruf | `completed` | `completed` |
| Server-Stderr | 0 Byte | 0 Byte |
| Prozess-Exitcode nach Schließen der Standardeingabe | 0 | 0 |

Die damalige EXE lieferte den vollständigen Bericht in einer Nachricht. Der verwendete Client konnte diese Nachricht empfangen. Die Messung bestätigt die Größenordnung der im Katalogbericht genannten Schätzung. Die Ursache des damaligen Verbindungsabbruchs bleibt offen. Ein weiterer großer Einzelabruf ist `plan_job`. Sein vollständiger Plan umfasste mit der aktualisierten EXE im selben Versuch 7.142.489 Byte.

## Dauerhafte Datei und seitenweiser Abruf

Die aktualisierte EXE speicherte den nativen Bericht vor der abschließenden Statusmeldung in der Ausgabefreigabe. Die Datei umfasste 5.450.318 Byte. Die unabhängig berechnete SHA-256-Prüfsumme stimmte mit dem vom Server gemeldeten Wert `49e0b42bdc58f179633d0356cd62b149b44749acf7fb3c360065a2a26b2416ef` überein. Die 5.408 per MCP gelesenen Zeilen stimmten in Inhalt und Reihenfolge mit der Datei überein. Bei einem Limit von 100 Zeilen waren das 55 Seiten. Die größte Antwort belegte einschließlich MCP-Verpackung 218.420 Byte. Der anschließende Statusabruf meldete erneut `completed`.

Ein eigener Regressionstest verwendete ein ZIP mit 1.352 Quellen und 13 belegten Zielpfaden. Der Server meldete 5.395 geschriebene und 13 übersprungene Ausgaben. Der Test fragte absichtlich zwei ungültige Seiten ab. Anschließend konnte derselbe Client Status und Bericht über die bestehende Verbindung erneut lesen. Die gespeicherte Datei ließ sich nach einem Serverneustart anhand ihrer SHA-256 prüfen. Kann der Server das Berichtsverzeichnis nicht anlegen, liefert er bei laufender Verbindung den Speicherfehler und ermöglicht weiterhin den Seitenabruf. [Abruf im Icon Katalog](mcp.md#große-abschlussberichte-abrufen)

## Versuch wiederholen

Führe die beiden Befehle im Stammordner des Repositorys aus. Sie benötigen Python ab 3.11 mit Pillow. Ersetze die Beispielpfade durch die Pfade zu den beiden MCP-Servern, die du vergleichen möchtest. Die Messung erzeugt eigene Bilder und räumt ihre temporären Verzeichnisse nach dem Lauf auf. Der Linux- und Windows-Integrationstest verwendet zusätzlich das ZIP und prüft die Fehlerfälle. [Messskript](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/tests/benchmarks/mcp_report_transport.py) · [Regressionstest](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/tests/integration/mcp_large_report.py)

```powershell
python tests/benchmarks/mcp_report_transport.py "D:/Vergleich/vorher/compression-mcp.exe" --json vorher.json
python tests/benchmarks/mcp_report_transport.py "D:/Vergleich/nachher/compression-mcp.exe" --json nachher.json
```

Die folgenden SHA-256-Prüfsummen identifizieren die Windows-Binärdateien dieser Messung. Neu gebaute EXE-Dateien, andere Pfadlängen und neue Job-IDs können abweichende Prüfsummen oder Nachrichtengrößen ergeben.

| EXE | SHA-256 |
|---|---|
| Im Katalog konfigurierte EXE zum Zeitpunkt des Vorfalls | `08edf6a0efc8544ebf4ccbe10a572c13c07fcc7fb1b86f7282e49fd1ad8eacce` |
| Aktualisierte EXE aus dem Windows-Vergleich | `3583df7351e270ce64b145a7caa950c4e9351ea2e8e3df26d5c8be73a90eaf95` |
