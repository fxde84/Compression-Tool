# Compression-Tool

Geplantes lokales Desktop-Werkzeug für Windows und Linux zum Optimieren, Skalieren und Konvertieren von Bildstapeln. Verlustfreie Optimierung in Originalgröße ist die Voreinstellung. Desktop-App, Kommandozeile und lokaler MCP-Server sollen dieselben Rezepte und denselben Bildkern verwenden.

## Projektstand

Der Rust-Kern optimiert statische PNGs mit Oxipng und vorhandene 8-Bit-DCT-JPEGs mit libjpeg-turbo in Originalgröße. Die CLI bietet `capabilities`, `plan` und `run`. Sie prüft je nach Format die Pixel oder den codierten Bildinhalt und die Metadaten. WebP im Produkt, Größenänderung und Stapelaufträge gehören zum weiteren Verlauf von Schritt 1. Tauri 2 ist für die Desktop-App freigegeben. [Projektübergabe](uebergabe-bildkompression.md) · [Technikwahl und Ordnerplan](docs/technikempfehlung.md) · [Funktionskatalog](docs/funktionskatalog.md)

## CLI bauen und verwenden

Im Projektordner mit stabilem Rust-Toolchain, CMake und C-Compiler bauen (unter Windows MSVC Build Tools und Windows SDK). Der Build übersetzt libjpeg-turbo aus den von Cargo bezogenen Quellen. Die CI verlinkt die Bibliothek statisch.

```sh
cargo build --release --locked --workspace
cargo run --release --locked -- capabilities
cargo run --release --locked -- run "input/Original.png" "output/Original.png"
```

Das Programm liegt unter `target/release/compression-tool.exe` (Windows) bzw. `target/release/compression-tool` (Linux). Der GitHub-Actions-Lauf für den betreffenden Commit enthält beide ausführbaren Dateien als Build-Artefakte. Bei einem unter Linux entpackten Artefakt bei Bedarf `chmod +x compression-tool` ausführen. [CLI und JSON-Bericht](docs/cli.md)

## Ersten Codec-Versuch ausführen

Der Test erzeugt ein kleines PNG im Speicher, kodiert es mit zwei WebP-Einstellungen und vergleicht die dekodierten RGBA-Werte, das ICC-Profil und die EXIF-Orientierung. Er läuft unabhängig vom späteren App-Build.

Mit Python 3.12 in einer virtuellen Umgebung im Projektordner ausführen:

```sh
python -m pip install Pillow==13.0.0 jpeglib==1.0.2
python tests/codec/test_webp_exact.py
```

Nach dem Release-Build unter Windows `python tests/integration/png_cli.py target/release/compression-tool.exe` und `python tests/integration/jpeg_cli.py target/release/compression-tool.exe` ausführen. Unter Linux den Programmpfad ohne `.exe` angeben. GitHub Actions führt die Tests auf Windows und Ubuntu aus. Private Testbilder gehören nach `tests/private/`, lokale Stapelquellen nach `input/` und erzeugte Ergebnisse nach `output/`.
