# Compression-Tool

Geplantes lokales Desktop-Werkzeug für Windows und Linux zum Optimieren, Skalieren und Konvertieren von Bildstapeln. Verlustfreie Optimierung in Originalgröße ist die Voreinstellung. Desktop-App, Kommandozeile und lokaler MCP-Server sollen dieselben Rezepte und denselben Bildkern verwenden.

## Projektstand

Schritt 0 der [Projektübergabe](uebergabe-bildkompression.md) umfasst Repository und Technikwahl. Der [Technikvergleich mit Ordnerplan](docs/technikempfehlung.md) schlägt Rust und Tauri 2 zur Abstimmung vor. Der [Funktionskatalog](docs/funktionskatalog.md) ordnet die geplanten Funktionen und Abnahmekriterien den Entwicklungsschritten zu.

## Ersten Codec-Versuch ausführen

Der Test erzeugt ein kleines PNG im Speicher, kodiert es mit zwei WebP-Einstellungen und vergleicht die dekodierten RGBA-Werte, das ICC-Profil und die EXIF-Orientierung. Er läuft unabhängig vom späteren App-Build.

Mit Python 3.12 in einer virtuellen Umgebung im Projektordner ausführen:

```sh
python -m pip install Pillow==13.0.0
python tests/codec/test_webp_exact.py
```

GitHub Actions verwendet dieselben Befehle auf Windows und Ubuntu. Build- und Startbefehle für die App folgen mit den jeweiligen ausführbaren Komponenten. Private Testbilder gehören nach `tests/private/`, lokale Stapelquellen nach `input/` und erzeugte Ergebnisse nach `output/`.
