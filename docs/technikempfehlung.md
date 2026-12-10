# Technikempfehlung und Ordnerplan

**Deutsch** · [English](en/technical-notes.md#architecture-and-build)

Technikentscheidung vom 27. November 2026. Die damalige Begründung und der erste Codec-Versuch sind hier dokumentiert. Die Ordnerübersicht beschreibt den Stand von Version 0.1.0.

## Empfehlung

Für den Bildkern, die Kommandozeile (CLI) und den lokalen MCP-Server fiel die Wahl auf Rust. Die Windows-Oberfläche nutzt Tauri 2 und TypeScript. Ausschlaggebend war, dass der Rust-Kern Oxipng direkt für die verlustfreie PNG-Optimierung einsetzen kann. Beide untersuchten Ansätze benötigen für die JPEG-Optimierung und den exakten Erhalt transparenter WebP-Pixel spezialisierte Bibliotheken.

| Kriterium | Rust mit Tauri 2 | C#/.NET mit Avalonia |
| --- | --- | --- |
| PNG | Oxipng als Bibliothek aus dem Kern aufrufen. Aufwand und erlaubte Reduktionen einzeln setzen. | Denselben Oxipng-Encoder als mitgeliefertes Programm aufrufen oder über eine native Bibliotheksgrenze integrieren. |
| JPEG und WebP | libjpeg-turbo und libwebp je Plattform anbinden. Zunächst kommen mitgelieferte Werkzeuge als nachvollziehbare Referenz infrage. | Dieselben Werkzeuge sind als Prozesse oder native Aufrufe nutzbar. Bei gleichem Codec und gleichen Einstellungen erwarten wir dieselben Qualitätsmerkmale. |
| Desktop und Installation | WebView2 unter Windows, WebKitGTK unter Linux. Windows-Installer kann die WebView2-Verteilung berücksichtigen. Rust und Web-Frontend haben getrennte Build-Schritte. | C# und XAML für die Oberfläche. Windows nutzt Win32, Linux hat eigene native Grafikabhängigkeiten. Eine eigenständige .NET-Veröffentlichung kann die Laufzeit je Zielsystem mitliefern. |
| Wartung | Cargo verwaltet Kern, CLI und MCP gemeinsam. Zusätzlich fallen Frontend-Pakete und Tests der beiden System-WebViews an. | Einheitliche Sprache für UI und Kern, NuGet für verwaltete Pakete. Bei Verwendung von Oxipng zusätzlich das passende native Artefakt je Plattform pflegen. |
| CLI und MCP | Eigenständige Programme mit gemeinsamer Rust-Bibliothek. Das offizielle Rust-MCP-SDK unterstützt den lokalen Transport über Standard-Ein- und -Ausgabe. | Konsolenprojekte können dieselbe .NET-Bibliothek referenzieren. Für den lokalen Server gibt es das offizielle C#-MCP-SDK. |

Beide Varianten eignen sich für die Desktop-App. Für dieses Projekt gewichte ich die direkt nutzbare PNG-Optimierung und den unabhängig vom Desktop baubaren Bildkern höher als den einheitlichen C#-Oberflächenstack. Aussagen über Installationsgröße, Geschwindigkeit oder Speicherverbrauch setzen Messungen an den späteren Builds voraus.

[Oxipng](https://github.com/oxipng/oxipng) · [Tauri-Voraussetzungen](https://v2.tauri.app/start/prerequisites/) · [Tauri-Windows-Installer](https://v2.tauri.app/distribute/windows-installer/) · [Avalonia-Plattformen](https://docs.avaloniaui.net/docs/supported-platforms) · [.NET-Veröffentlichung](https://learn.microsoft.com/en-us/dotnet/core/deploying/) · [Rust-MCP-SDK](https://github.com/modelcontextprotocol/rust-sdk) · [C#-MCP-SDK](https://github.com/modelcontextprotocol/csharp-sdk)

## Codec-Pfade und Qualitätsnachweise

| Fall | Vorgeschlagene Einstellung | Nachweis vor Freigabe |
| --- | --- | --- |
| PNG in Originalgröße | Oxipng mit schnellem und gründlichem Preset. Alpha-Optimierung, 16→8-Bit-Skalierung und Reduktionen von Farbtiefe und Farbtyp für den strikten Erhalt abschalten. Metadaten standardmäßig behalten. | Dekodierte Kanäle in Originalpräzision einschließlich unsichtbarem RGB, Farbtiefe, ggf. RGBA-Farbtyp, ICC und relevante Chunks prüfen. Wenn ein erforderlicher Chunk entfällt oder keine Ersparnis entsteht, bei unverändertem Auftrag Originalbytes anbieten. |
| Bestehendes JPEG | libjpeg-turbo als Bibliothek einbinden und die Huffman-Codierung auf den vorhandenen DCT-Koeffizienten optimieren. Größenänderung mit JPEG-Ausgabe bleibt ein eigener, verlustbehafteter Auftrag. | Quantisierte Koeffizienten, Quantisierungstabellen und Sampling je Komponente vergleichen. Zusätzlich ICC-Segmente und EXIF-Orientierung kontrollieren. |
| WebP | Für strikte RGBA8-Ausgabe libwebp mit `lossless` und `exact`. ICC, EXIF und XMP nach Auftragsregel ausdrücklich übernehmen. Verlustbehaftete Kodierung separat anwählbar. | Dekodierte RGBA8-Bytes und verlangte Metadaten vergleichen. 16-Bit-Quellen bei gefordertem Erhalt der Farbtiefe und Mehrbildquellen bei einem Einzelbild-Encoder bereits in der Planung ablehnen. |
| Größenänderung | Kandidat `fast_image_resize`. Für weiche Ränder in einen definierten linearen Arbeitsfarbraum überführen, Alpha für die Filterung vormultiplizieren und zur Ausgabe zurückwandeln. Nächster Nachbar für Pixelgrafik. | Referenzkanten auf hellen und dunklen Flächen vergleichen. Bei profilbehafteten Quellen Farbraum und Rücktransformation prüfen. Jede Zielgröße aus der Quelle ableiten. |

[Oxipng-Optionen](https://docs.rs/oxipng/latest/oxipng/struct.Options.html) · [jpegtran](https://github.com/libjpeg-turbo/libjpeg-turbo/blob/main/doc/usage.txt) · [cwebp-Optionen](https://developers.google.com/speed/webp/docs/cwebp) · [WebP-Lossless-Bitstream](https://developers.google.com/speed/webp/docs/webp_lossless_bitstream_specification) · [fast_image_resize](https://docs.rs/fast_image_resize/)

## Erster Versuch

Unter Windows x64 durchlief dasselbe erzeugte 3 × 2 RGBA-PNG zwei Kodierungen mit Pillow 13.0.0 und libwebp 1.6.0. Es enthält zwei farbige Pixel mit Alpha 0, zwei mit Teiltransparenz und zwei deckende Pixel. Beide Läufe verwendeten `lossless=True`, `method=4` sowie dieselben explizit übergebenen ICC- und EXIF-Daten.

| Messung nach dem Dekodieren | `exact=False` | `exact=True` |
| --- | --- | --- |
| Pixel mit geänderten RGBA-Werten | 2 von 6, beide bei Alpha 0 | 0 von 6 |
| Alphakanal und Abmessungen | identisch | identisch |
| ICC-Profil und EXIF-Orientierung 6 | erhalten | erhalten |

Der WebP-Referenztest ist auf Windows und Ubuntu erfolgreich durchgelaufen. Der Bildkern verwendet Oxipng, die Transformation von libjpeg-turbo und libwebp für WebP-Einzelbilder. Der WebP-Auftrag übernimmt ICC, EXIF und XMP und vergleicht nach dem Kodieren die dekodierten Kanäle entsprechend dem gewählten Modus. Die ausführbare CLI benötigt dafür keine separaten Codec-Programme. Die Stapelmessungen und der Start der Windows-App sind inzwischen dokumentiert. [Stapelmessungen](leistung-stapel.md) · [Windows-App starten](handbuch.md#windows-oberfläche-starten) · [WebP-Versuch](https://github.com/fxde84/FX-Compress-and-Convert/actions/runs/45997846185) · [CLI und Qualitätsprüfungen](cli.md)

[Testcode](../tests/codec/test_webp_exact.py) · [Wiederholung](handbuch.md#lokal-testen) · [Pillow-WebP-Optionen](https://pillow.readthedocs.io/en/stable/handbook/image-file-formats.html#webp)

## Ordnerstruktur der Version 0.1.0

Alle Pfade beziehen sich auf die Projektwurzel.

| Pfad | Verantwortung |
| --- | --- |
| `crates/core/` | Bild- und Auftragskern. Liest Quellen, plant Aufträge, steuert Codecs und Stapel, prüft Ausgaben und liefert Berichte. Hier gelten gemeinsame Regeln für Transparenz, Dateikonflikte, Abbruch und Metadaten. |
| `apps/desktop/` | Tauri-Projekt mit TypeScript-Oberfläche und Rust-Anbindung in `src-tauri/`. Dateiauswahl, Rezepteditor, Vorschau, Fortschritt und Ergebnisansicht. Der Rust-Teil ruft den Kern direkt auf. |
| `apps/cli/` | Eigenständiges Konsolenprogramm. Übersetzt Befehle und versioniertes JSON in Kernaufrufe. Ergebnisse gehen an stdout, Fortschritt und Diagnosen an stderr. |
| `apps/mcp/` | Lokaler MCP-Server über stdio für Funktionen wie `plan_job`, `run_job` und `get_report`. Prüft die freigegebenen Quell- und Zielordner und nutzt dieselben Kernoperationen. |
| `examples/` | Ausführbare JSON-Beispiele für Aufträge und Rezepte. Die Felder und die Schnittstellen beschreiben die [CLI-Anleitung](cli.md) und die [MCP-Anleitung](mcp.md). |
| `tests/` | `codec/` enthält die Codec-Versuche, `fixtures/` die Referenzdateien, `integration/` die Abnahmetests und `benchmarks/` die Messskripte. |
| `docs/` | Windows-Handbuch, Anleitungen für CLI und MCP, Funktionskatalog, technische Entscheidungen und Messberichte. |
| `.github/workflows/` | Manuell gestarteter Build mit Tests auf Windows und Linux. |

## Ursprüngliche Entwicklungsreihenfolge

Der erste Meilenstein war ein CLI-Auftrag für ein 4000 × 4000 Pixel großes PNG. Vom Plan bis zum Ergebnisbericht sollte er Originalmaße, Pixelwerte, Farbtiefe, Dateigröße und Erhalt der Quelle prüfen. Danach folgten JPEG und WebP sowie mehrere Ausgaben pro Quelle. Die Windows-App und der lokale MCP-Server nutzen diesen gemeinsamen Verarbeitungskern. [Funktionskatalog und Abnahmetests](funktionskatalog.md)
