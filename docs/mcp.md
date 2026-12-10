# Medien mit dem lokalen MCP-Server verarbeiten

**Deutsch** · [English](en/mcp.md)

Mit `compression-mcp` kann ein MCP-Client Bilder, Audio und Videos auf deinem Windows- oder Linux-Rechner verarbeiten. MCP steht für *Model Context Protocol*. Der Client startet das Programm und kommuniziert über die Standardein- und -ausgabe (STDIO). Du legst fest, aus welchem Ordner der Server lesen und in welchen er schreiben darf. Der Client erhält unter anderem Pfade, Bildmaße, Prüfsummen und Exportberichte.

Beginne mit der [Einrichtung](#einmalige-einrichtung). Einen Beispielauftrag für Bilder findest du im [Katalogtest](#erster-katalogtest-mit-vier-mastern). Für [Audio](#audiodateien-exportieren) und [Video](#mp4-oder-webm-aus-einer-obs-aufnahme-erzeugen) gibt es eigene Werkzeuge.

## Einmalige Einrichtung

1. Besorge die Kommandozeilenprogramme für dein Betriebssystem. Die Windows-Downloads im Release 0.1.0 enthalten die Desktop-App. Die CLI und der MCP-Server liegen im Artefakt `compression-tool-Windows-x64` bzw. `compression-tool-Linux-x64` eines erfolgreichen manuellen Builds. Entpacke das Artefakt. Unter Windows heißen die Programme `compression-mcp.exe` und `compression-tool.exe`. Unter Linux führe im entpackten Ordner `chmod +x compression-mcp compression-tool` aus. Du kannst beide Programme auch lokal mit `cargo build --release --locked -p compression-mcp -p compression-tool` bauen. Sie liegen dann unter `target/release`. [Bauanleitung](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/handbuch.md#cli-bauen-und-verwenden)
2. Lege zwei Testordner an, etwa `D:/Icon-MCP-Test/Quelle` und `D:/Icon-MCP-Test/Lieferungen`. Für den optionalen Katalogtest kopierst du vier eigene 512 × 512 Pixel große RGBA-PNGs nach `Quelle/Master`, je zwei Farbvarianten von zwei Motiven. Behalte Kategorien und Dateinamen bei, etwa `Quelle/Master/livestreaming/mikrofon__lavendel.png`.
3. Für Codex den folgenden Eintrag in die projektbezogene `.codex/config.toml` deines **vertrauenswürdigen** Projekts aufnehmen. Die drei Pfade an die tatsächlichen Ordner anpassen. Eine vorhandene Konfiguration um den Abschnitt ergänzen. Unter Linux dieselben Argumente mit absoluten Linux-Pfaden und ohne `.exe` verwenden. [Codex-MCP-Konfiguration](https://developers.openai.com/codex/mcp/) · [Projektbezogene Einstellungen](https://developers.openai.com/codex/config-basic/)

```toml
[mcp_servers.bildkompression]
command = 'D:/Werkzeuge/FX-Compress-Convert/compression-mcp.exe'
args = ['--source-root', 'D:/Icon-MCP-Test/Quelle', '--output-root', 'D:/Icon-MCP-Test/Lieferungen']
```

In einer neuen Sitzung im konfigurierten Projekt `get_capabilities` des Servers **bildkompression** aufrufen. Die Antwort zeigt die aktiven Freigaben. Gib Mediendateien relativ zum freigegebenen Quellordner an, die gewünschten Zielpfade relativ zum freigegebenen Ausgabeordner. Quell- und Zielordner müssen beim Start existieren. Unterverzeichnisse für die geplanten Ausgaben erzeugt der Export. Normale lokale Testordner verwenden und während eines Laufs dort keine Verzeichnisse durch Links oder Junctions ersetzen.

### Windows-Freigaben nach einem Pfadwechsel prüfen

1. Im betreffenden Katalogprojekt die absoluten Pfade für die EXE, `--source-root` und `--output-root` prüfen. Nach einer Änderung in den MCP-Einstellungen den Server speichern und **Neu starten**. Bei einer per Hand bearbeiteten Projektkonfiguration einen frischen Client im vertrauenswürdigen Projekt öffnen. Mit `get_capabilities` die tatsächlich laufenden Werte von `source_root` und `output_root` mit der Konfiguration vergleichen. [MCP-Einrichtung in Codex](https://developers.openai.com/codex/mcp/)
2. Zum Lesetest `check_images` für eine bekannte Datei mit `{"root":"source","files":["Master/Probe.png"]}` aufrufen. Die gemeldete SHA-256 lässt sich in PowerShell mit `Get-FileHash -LiteralPath 'D:/Icon-MCP-Test/Quelle/Master/Probe.png'` vergleichen.
3. Für einen Schreibtest einen eigenen temporären Lieferordner freigeben. Eine Bildkopie mit `plan_job` für einen neuen Unterordner planen, `run_job` ausführen und nach Abschluss `get_report` abrufen. Eine verifizierte Ausgabe und die passende Prüfsumme über `check_images` mit `root: "output"` bestätigen den Schreib- und Lesezugriff an diesem Ziel. Ein erfolgreicher Plan allein prüft die Schreibrechte noch nicht.

Scheitert bereits die Verbindung, enthält die Standardfehlerausgabe des Servers das betroffene Argument, den Ordnerpfad und die Ursache. Bei **„Vollständigen Ordnerpfad auflösen … Zugriff verweigert (os error 5)“** konnte der MCP-Prozess die Freigabe nicht kanonisch auflösen. Das kann in einer Windows-Sandbox auch dann passieren, wenn dieselbe Bilddatei über ihren bekannten Pfad lesbar ist. Für diesen Ordner den erlaubten Dateizugriff des Clients und die Windows-Ordnerrechte prüfen. Die Quelle benötigt Lesezugriff, der Zielordner benötigt für den Export zusätzlich Rechte zum Anlegen von Unterordnern und Dateien. Tritt die Zugriffsverweigerung erst beim Export auf, stehen Zielpfad und Dateifehler in der betroffenen Ausgabe von `get_report`. [Windows-Sandbox](https://developers.openai.com/codex/windows/)

## Audiodateien exportieren

Mit `inspect_audio` und `{"source":"Aufnahmen/Intro.wav"}` erhältst du Codec, Kanalzahl, Abtastrate, Dauer und Dateigröße. `get_capabilities` zeigt die verfügbaren Audioencoder unter `core.audio.profiles`.

Rufe `plan_audio` beispielsweise mit `{"source":"Aufnahmen/Intro.wav","destination":"Web/Intro.mp3","bitrate_kbps":96}` auf. Die Pfade beziehen sich auf die konfigurierte Quell- bzw. Ausgabefreigabe. Für WAV und FLAC entfällt die Bitrate. Prüfe den Zielpfad und übergib die erhaltene `plan_id` an `run_job`. Nutze die `job_id` für `get_job_status`, `cancel_job` und `get_report`. Der Bericht enthält `kind: "audio_export"` sowie die tatsächlichen Dateigrößen einer geschriebenen Ausgabe. [Unterstützte Formate](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#audiodateien-umwandeln)

## MP4 oder WebM aus einer OBS-Aufnahme erzeugen

Der Server verwendet dieselben lokalen Videowerkzeuge wie die CLI. `get_capabilities` meldet unter `core.video.profiles` die Verfügbarkeit von `mp4_h264_aac` und `webm_vp9_opus` auf dem Server. Die Sitzung verwendet die konfigurierten Quell- und Zielordner.

1. Rufe `inspect_video` mit `{"source":"Aufnahmen/Stream.mkv"}` auf. Lies bei mehreren OBS-Tonspuren den absoluten `index` der gewünschten Spur aus `audio_tracks`.
2. Rufe `plan_video` mit `{"source":"Aufnahmen/Stream.mkv","destination":"Web/Clip.webm","audio_stream":2,"max_bytes":25000000}` auf. Das optionale `max_bytes` begrenzt die vollständige Ausgabedatei in Byte. Die Endung `.webm` wählt VP9 und Opus, `.mp4` wählt H.264 und AAC. Bei einer einzigen Tonspur oder einer stummen Aufnahme kannst du `audio_stream` weglassen.
3. Kontrolliere Quelle, Ziel und Tonspur im Plan. Starte `run_job` mit der erhaltenen `plan_id`. Für Status und Abbruch übergib die `job_id` an `get_job_status` bzw. `cancel_job`.
4. Hole den Abschlussbericht mit `get_report` und der `job_id`. `summary.kind` und `report.kind` nennen das Profil als `video_mp4` oder `video_webm`. `report.status` unterscheidet `written`, `skipped_existing`, `byte_limit_unmet` und `cancelled`. Bei `byte_limit_unmet` liefern auch der Auftragsstatus und die Berichtszusammenfassung das angeforderte `max_bytes` und die kleinste getestete Dateigröße `smallest_tested_bytes`. Die Sitzung speichert auch den vollständigen Videobericht mit Prüfsumme im Berichtsordner der Ausgabefreigabe.

### Mehrere Aufnahmen in einem Auftrag

Mit `plan_video_batch` legst du die Reihenfolge, das gemeinsame Format (`mp4` oder `webm`) und den Zielordner unter der Ausgabefreigabe fest. Ein Punkt als `output_root` verwendet direkt die Freigabe. Wähle je Quelle den absoluten Streamindex aus `inspect_video`. Jede Byteobergrenze gilt für die komplette jeweilige Ausgabe.

```json
{
  "output_root": "Web",
  "format": "mp4",
  "items": [
    {"source": "Runde 1.mkv", "audio_stream_index": 2, "max_bytes": 25000000},
    {"source": "Runde 2.mp4", "audio_stream_index": 1, "max_bytes": 10000000}
  ]
}
```

Prüfe in `plan.items` alle Ziele und mögliche Zeilenfehler. Starte den Stapel mit `run_job` und der `plan_id`. Unter `get_job_status` stehen die Anzahl der abgeschlossenen Aufnahmen und die Gesamtzahl. `cancel_job` stoppt den aktiven Export und die Warteschlange. Der Abschlussbericht meldet `completed`, `partial`, `failed` oder `cancelled`. Jede Zeile enthält einen Einzelbericht oder eine Fehlermeldung. Bei einem verfehlten Uploadlimit steht die kleinste getestete Größe unter `items[].report.smallest_tested_bytes`. Für große Stapel liefert `get_report` mit `view: "page"`, `offset` und `limit` die Zeilen in Auftragsreihenfolge.

## Erster Katalogtest mit vier Mastern

Dem Katalog-Chat das [Vier-Größen-Rezept](../examples/icon-katalog.json) als JSON-Inhalt oder Datei mitgeben. Der Client übergibt den **Inhalt des Rezepts** im Feld `recipe`. Das folgende Beispiel ist ein Startauftrag für den Chat.

> Nutze den lokalen MCP-Server bildkompression. Prüfe meine vier Testmaster unter Master mit check_images auf 512 × 512 Pixel und RGBA. Plane mit dem beigefügten Vier-Größen-Rezept, input „Master“ und output „Erstlauf/Teststil“. Zeige mir die 16 Zielpfade, bevor du exportierst. Nach meiner Freigabe führe den Plan aus und prüfe Bericht, tatsächliche Maße, Transparenz und die Pixelprüfsummen der 512er.

Das Rezept erzeugt je Master `PNG-512`, `PNG-256`, `PNG-128` und `PNG-64` und übernimmt die darunterliegenden Kategorieordner. Die drei kleineren Bilder entstehen jeweils direkt aus dem 512er-Master. Für die 512er-Originalgröße vergleicht man Breite, Höhe und `rgba16_sha256` zwischen Quelle und Lieferung. Der Dateihash `sha256` darf sich bei der verlustfreien Optimierung ändern. Wenn der Auftrag bytegleiche Master vorschreibt, verwende das [Rezept mit bytegleicher Masterkopie](../examples/icon-katalog-original-und-kleingroessen.json). `get_capabilities` führt dafür `copy_original` unter `core.operations`. Der Bericht bestätigt den Dateihash jeder erfolgreich erstellten Kopie unter `output_sha256` und den zugehörigen Quellhash unter `plan.source_sha256`.

## Zweiter Katalogtest mit einer fehlenden 128er-Datei

1. Einen separaten Testbestand aus **15** geprüften Dateien vorbereiten und ihre relativen Pfade und SHA-256-Werte festhalten. Genau eine 128er-Datei eines Motivs und einer Farbe auslassen.
2. Das [128er-Rezept](../examples/icon-katalog-128.json) mit genau einem Eintrag in `files` planen, beispielsweise `["Master/livestreaming/mikrofon__lavendel.png"]`. Als `output` einen neuen Lieferordner wie `Nachtrag/Teststil/PNG-128/livestreaming` verwenden. Bei Einzeldateiauswahl gibt dieses Ziel die Kategorie vor. Der Plan muss genau einen Zielpfad ausweisen.
3. Nach dem Export die Lieferdatei mit `check_images` und `root: "output"` prüfen. Der Katalog-Prüfer ordnet die Lieferung über Motiv-ID, Farbe und Größe zu. Beim anschließenden Kopieren in den **Testbestand** muss die neue Datei denselben Dateihash wie die Lieferung haben. Die 15 vorhandenen Pfade und Dateihashes müssen weiter übereinstimmen.

## Werkzeuge und Rückgaben

Die maschinenlesbaren Eingabeschemata liefert MCP `tools/list`. Erfolgreiche Werkzeugaufrufe geben JSON in `structuredContent` zurück. Bei `isError: true` den Fehler des Aufrufs auswerten. Ein laufender Auftrag kann unabhängig davon im Schlussbericht übersprungene oder fehlgeschlagene Einzeldateien enthalten.

| Werkzeug | Eingabe | Ergebnis |
|---|---|---|
| `get_capabilities` | `{}` | Freigegebene Verzeichnisse, MCP-Funktionen und Bild-, Audio- und Video-Unterstützung unter `core`. |
| `check_images` | `files` mit relativen Dateipfaden, optional `root` als `source` oder `output` | Tatsächliche Dateigröße, SHA-256, Format, Maße, Farbtyp und Bittiefe. Bei PNG zusätzlich SHA-256 der dekodierten RGBA-Pixel als vier 16-Bit-Kanäle in Big-Endian-Reihenfolge. |
| `plan_job` | `recipe`, genau eines von `input` (Ordner oder ZIP) und `files` (Dateiliste), sowie `output`. Optional `threads` und `ram_mib` als positive ganze Zahlen, `delivery_mode` als `record` oder `check`. | `plan_id`, CLI-kompatibler `plan` mit Quellen, Einzelzielen und Leistungsschätzungen sowie `workload` mit dem geplanten PNG-Kompressionsaufwand. |
| `get_delivery_page` | `plan_id` aus einer Lieferprüfung, `offset` (ab 0), optional `limit` (1 bis 100) | Weitere geprüfte Varianten unter `entries`. `next_offset` gibt den Start der nächsten Seite an. |
| `run_job` | `plan_id` | Startet den geprüften Auftrag im Hintergrund und liefert `job_id`. Erneutes Starten derselben Plan-ID liefert denselben Lauf. |
| `get_job_status` | `job_id` | Status und Fortschritt über `completed_outputs` und `total_outputs`. |
| `get_report` | `job_id`, optional `view`, `offset`, `limit` | Zusammenfassung und Verweis auf die vollständige JSON-Datei. Kleine Berichte stehen beim Standardabruf weiterhin auch unter `report`. Einzelzeilen lassen sich seitenweise abrufen. |
| `inspect_video` | `source` | Videoeigenschaften und absolute Indizes der Tonspuren. |
| `plan_video` | `source`, `destination`, optional `audio_stream` und `max_bytes` | MP4- oder WebM-Exportplan mit einer Ausgabe und einer `plan_id` für `run_job`. |
| `plan_video_batch` | `output_root`, `format`, `items` | Videostapel mit Tonspur und optionalem Uploadlimit je Aufnahme planen. |
| `inspect_audio` | `source` | Audioeigenschaften und Größe der Quelldatei. |
| `plan_audio` | `source`, `destination`, optional `bitrate_kbps` | Audioexportplan mit einer Ausgabe und einer `plan_id` für `run_job`. |
| `cancel_job` | `job_id` | Fordert einen Abbruch an. Eine laufende Einzelverarbeitung kann noch fertig werden. Bereits geschriebene Dateien stehen im Bericht. |

`workload.total_outputs` zählt alle Ziele. `existing_outputs` zählt die zum Planungszeitpunkt belegten Ziele. Unter `pending_png` steht je Preset, wie viele freie Ziele eine PNG-Optimierung oder eine Skalierung nach PNG erfordern. Bei einer geplanten erweiterten PNG-Suche erläutert `hint` den höheren Aufwand. Für eine Laufzeitschätzung einige repräsentative Quellen mit denselben Größen und Presets in ein frisches Ziel exportieren und die gemessene Zeit pro Quelle auf den Stapel hochrechnen. [Messung an einem RGBA-Stapel](rgba-stapel.md)

Mit `"preset": "adaptive"` wählt eine PNG-Variante die adaptive verlustfreie Optimierung. `get_capabilities` führt sie in `core.png.lossless_search_presets`. Der Plan zählt die ausstehenden adaptiven Ausgaben unter `workload.pending_png.adaptive`. Farb- und Alphawerte bleiben bei der Kompression erhalten. [Adaptive PNG-Optimierung](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#adaptive-png-optimierung)

Das [schnelle Kleingrößenrezept](../examples/icon-katalog-kleingroessen-schnell.json) verwendet `fast_rgba` und erzeugt 256, 128 und 64 Pixel jeweils direkt aus dem Master mit `smooth`. Für eine zusätzliche bytegleiche 512er-Ausgabe eine Variante `{"folder":"PNG-512","copy_original":true}` aufnehmen.

Für detailbetonte 64er gibt es ein [Rezept mit Lanczos 3](../examples/icon-katalog-lanczos-64.json). Die 128er und 256er verwenden darin weiterhin `smooth`. Vor dem Einsatz eines neuen Servers zeigt `get_capabilities` unter `core.resize.resampling` die verfügbaren Filter. Im Plan und im Schlussbericht steht die Wahl je Ausgabe unter `resize.settings.resampling` im jeweiligen Einzelplan. [Abgleich mit freigegebenen 64er-Referenzen](rgba-stapel.md#welcher-filter-passt-für-64-pixel)

Der Server bewahrt die Originale. Bereits belegte reguläre Zieldateien werden übersprungen. Pro Serververbindung kann ein Export laufen. Die Sitzung behält bis zu 32 Pläne einschließlich ihrer Berichte. Für einen weiteren Plan gibt sie den ältesten inaktiven Eintrag frei. Die gespeicherten Berichtsdateien stehen auch nach Sitzungsende zur Verfügung.

Für `check_images` werden PNG, JPEG, WebP, TIFF, HEIC, GIF und PSD unterstützt. PSD-Quellen werden von `plan_job` als WebP in Dokumentauflösung oder einer gewählten Größe geplant. Die unterstützten PSD-Dateien und Grenzen sind in der [CLI-Anleitung](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#photoshop-dateien-als-webp) beschrieben.

Die Pixelprüfsumme bei PNG berücksichtigt auch unsichtbares RGB und die unteren Bits von 16-Bit-Mastern. Sie beschreibt die gespeicherten Pixel vor Anwendung von ICC oder EXIF-Ausrichtung. Farbprofile und Orientierung sind eigene Bildeigenschaften.

## Große Abschlussberichte abrufen

Ob der verbundene Server die Funktion anbietet, zeigt `get_capabilities` unter `reports`. Sobald der Bildkern einen vollständigen Bericht liefert, schreibt ihn der Exportworker in die konfigurierte **Ausgabefreigabe**. Das gilt auch für Aufträge mit Teilfehlern oder einem bestätigten Abbruch. Der Server liest die geschriebenen Bytes zur SHA-256-Prüfung zurück und veröffentlicht die Datei unter `.bildkompression-berichte/<Job-ID>-<SHA-256>.json`. Ein vorhandener Dateiname wird geschützt. Die Datei enthält den nativen Bericht einschließlich der Quell- und Zielpfade.

1. Mit `get_job_status` auf den endgültigen Status warten. Schon diese Antwort enthält bei erfolgreicher Speicherung `report_file.path` (relativ zur Ausgabefreigabe), `report_file.bytes` und `report_file.sha256`. Zum Prüfen unter Windows `Get-FileHash -Algorithm SHA256 -LiteralPath '…'` auf die angegebene Datei anwenden.
2. Für die Zähler `get_report` mit `{"job_id":"…","view":"summary"}` aufrufen. Unter `summary` stehen Gesamtzahl, geschriebene, übersprungene, fehlgeschlagene und abgebrochene Ausgaben. Ohne `view` liefert der Standardabruf bei einem nativen Bericht bis 128 KiB zusätzlich `mode: "full"` und `report`, bei größeren Berichten `mode: "summary"`.
3. Für einzelne Ausgaben mit `{"job_id":"…","view":"page","offset":0,"limit":50}` beginnen. Die Zeilen stehen in `outputs`. Den zurückgegebenen `next_offset` für die nächste Seite verwenden, bis er `null` ist. Eine Seite enthält bis zu 100 Zeilen und höchstens 128 KiB natives JSON für das Zeilenarray. Die MCP-Verpackung kommt hinzu. Übersteigt eine einzelne Zeile dieses Budget, nennt der Toolfehler den Index und verweist bei erfolgreicher Speicherung auf die vollständige Datei.

Nach einer getrennten Verbindung beim bekannten Dateipfad weiterlesen. Ist nur die Job-ID bekannt, im Berichtsordner nach `<Job-ID>-*.json` suchen. MCP-Job-IDs und Seitenabrufe gehören zur ursprünglichen Sitzung. Wenn das Speichern des Berichts fehlschlägt, steht die Ursache unter `report_file_error`. Der Exportstatus beschreibt weiterhin das Ergebnis des Auftrags. Der Bericht lässt sich in der laufenden Sitzung weiter abrufen. [Nachmessung am Comic-Look-Fall](mcp-bericht-comic-look.md)

## Dateigrößenlimit im Stapelplan

Rezepte mit `outputs[].when` verwenden dieselben Bedingungen wie die Windows-App und die CLI. `plan_job` gibt die Gründe pro ausgelassener Variante unter `plan.omitted_variants` zurück. `workload.total_outputs` und der Fortschritt zählen die zur Ausführung vorgesehenen Varianten. Die Anzahl der bedingt entfallenen Varianten steht in `workload.omitted_variants` und nach dem Lauf in `summary.omitted_variants`. Die Gründe stehen auch im vollständigen Bericht. [Rezeptfelder und Beispiel](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#bedingungen-pro-rezeptvariante)

Bei JPEG- und WebP-Ausgaben mit Größenlimit übergibt `plan_job` die Rezeptfelder `max_bytes`, optional `min_quality` und `quality`, an den gemeinsamen Bildkern. Der fertige Bericht enthält das gemessene Suchergebnis je bearbeiteter Variante unter `byte_limit`. [Felder und Verhalten bei überschrittenem Limit](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#verbindliche-dateigröße-je-jpeg--oder-webp-ausgabe)

## Ressourcen im Stapelplan

Bei jedem neuen Stapel zeigt `plan.performance` das wirksame Threadlimit, das RAM-Budget in Bytes und die geschätzte Anzahl gleichzeitig verarbeiteter Eingaben. `plan.inputs[].estimated_ram_bytes` gibt die Schätzung für jede einzelne Quelle an. Beispielsweise begrenzen `"threads": 8` und `"ram_mib": 4096` als Argumente von `plan_job` diesen Auftrag. Ohne Angaben verwendet der Server die automatische Ermittlung und etwaige lokal gesetzte Umgebungsgrenzen. Die Grenzen des bestätigten Plans gelten beim späteren `run_job`. [Felder und Verhalten des Bildkerns](https://github.com/fxde84/FX-Compress-and-Convert/blob/v0.1.0/docs/cli.md#parallelverarbeitung-und-ram-budget)

## Prüfung ohne Katalogdaten

Im Quellrepository verwenden die Integrationstests Python mit Pillow und PyPNG. Sie erzeugen eigene Testmotive und vergleichen die Ergebnisse von MCP und CLI. Für den optionalen echten Katalog-Prüfer kann `--catalog-checker` mit dem Pfad zu `04_dokumentation/werkzeuge/icon_alpha_rueckimport.py` ergänzt werden. Alle Prüfdaten dafür liegen im temporären Verzeichnis des Tests.

```powershell
python tests/integration/icon_mcp.py target/release/compression-tool.exe target/release/compression-mcp.exe
python tests/integration/mcp_jobs.py target/release/compression-mcp.exe
```

Der offizielle MCP Inspector lässt sich mit `npx --yes @modelcontextprotocol/inspector@2.17.0` starten. Getestet mit Node.js 24.22.1. Im Browser **STDIO** wählen. Als **Command** den absoluten Programmpfad und als **Args** die beiden Ordnerargumente wie in der Codex-Konfiguration eintragen. Unter **Tools** die Werkzeugliste laden und `get_capabilities` aufrufen. Zum Test einer einzelnen Datei in `plan_job` die folgenden Argumente verwenden und den Bildnamen an die Testquelle anpassen. [MCP Inspector](https://modelcontextprotocol.io/docs/tools/inspector)

```json
{
  "recipe": { "schema_version": 1, "outputs": [{}] },
  "files": ["Master/livestreaming/mikrofon__lavendel.png"],
  "output": "Inspector-Test"
}
```

In derselben Verbindung die zurückgegebene `plan_id` an `run_job` übergeben. Mit der erhaltenen `job_id` erst `get_job_status` und nach Abschluss `get_report` aufrufen.
