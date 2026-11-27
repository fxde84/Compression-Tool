# Funktionskatalog

Erster Planungsstand aus der [Übergabe](../uebergabe-bildkompression.md), 27. November 2026. Die Spalte „Abnahme“ beschreibt die geplante Prüfung. Der bisher ausgeführte WebP-Codec-Versuch ist im [Technikvergleich](technikempfehlung.md) dokumentiert.

| Funktionsreferenz | Geplanter Umfang | Abnahme |
| --- | --- | --- |
| Caesium · Komprimieren und Konvertieren | Originalgröße und verlustfreie Optimierung als Standard. Opt-in für Qualität und Ziel-Dateigröße. Vorschau und Ergebnis je Ausgabe. | Einen 4000 × 4000-PNG-Export optimieren, Originalmaße und Kanäle vergleichen. Bei unerreichbarem Byte-Ziel das beste erreichte Ergebnis melden. Abmessungen nur bei erlaubter Änderung anpassen. |
| PNGGauntlet · vertiefte PNG-Optimierung | Schnelles und gründliches Preset auf demselben Optimierer. | Dieselben Quellen mit beiden Stufen verarbeiten. Pixelgleichheit in Originalpräzision, Alpha, Profile, Bytes und Laufzeit erfassen. Bei fehlender Ersparnis die unveränderte Quelle als Ausgabe anbieten. |
| XnConvert · Stapel und Rezepte | Reihenfolge, mehrere Ausgaben, freie Maße, Namensmuster, Unterordner, Metadaten und Ausnahmen je Quelle. | Einen rechteckigen Fotoordner mit mehreren Zielgrößen und Formaten aus den jeweiligen Originalen ausgeben. In einem gemischten Auftrag Überschreibungen je Quelle, Konflikte und Teilfehler prüfen. |
| XnConvert · Ausbau der Aktionen | Weitere Transformationen wie Drehen, Spiegeln und freies Zuschneiden, außerdem Farbkorrekturen, Filter und Wasserzeichen. | Pro Aktion Ein- und Ausgabe, Reihenfolge und Wechselwirkung mit Transparenz anhand von Referenzen belegen. |

[Caesium](https://saerasoft.com/caesium/) · [PNGGauntlet](https://pnggauntlet.com/) · [XnConvert](https://www.xnview.com/en/xnconvert/)

## Geplante Formatunterstützung

Die CLI optimiert PNG, JPEG und verlustfrei kodiertes WebP in Originalgröße. JSON-Aufträge können mehrere explizit angegebene Quellen mit frei gewählten Zielgrößen, Formaten und Presets kombinieren. Der Integrationstest prüft einen Ordner mit Hoch- und Querformat, gemischte Formate und Einstellungen, Transparenz, Kollisionen und Teilfehler. Die Metadaten- und Farbtiefenunterstützung für Größenänderungen ist im CLI-Vertrag aufgeführt. [CLI-Funktionsumfang und Prüfverfahren](cli.md)

| Format | Eingabe und Ausgabe für die erste Version | Grenzen und Qualität |
| --- | --- | --- |
| PNG | Statische PNGs lesen und verlustfrei schreiben. Originaloptimierung mit mehreren Aufwandsstufen. | Farbtyp, Farbtiefe einschließlich 16 Bit, ICC und Alpha nach Vorgabe prüfen. APNG separat erfassen. |
| JPEG | Vorhandene DCT-JPEGs ohne neue Quantisierung optimieren. Neue JPEGs nach expliziter Wahl verlustbehaftet schreiben. | ICC und Orientierung berücksichtigen. JPEG besitzt keinen Alphakanal. Bei gefordertem Alpha bereits in der Planung ablehnen. |
| WebP | Statische WebP-Bilder lesen. Exakte verlustfreie RGBA8-Ausgabe und bewusst gewählte verlustbehaftete Ausgabe anbieten. | Unsichtbare RGB-Werte, ICC, EXIF und XMP nach gewähltem Profil prüfen. Bei gefordertem Erhalt von 16 Bit oder mehreren Frames ungeeignete Ausgaben ablehnen. |
| Erweiterungen | TIFF, GIF, AVIF, Animation und Mehrseitenbilder einzeln bewerten. | Erst nach Nachweis der Fähigkeiten je Richtung, Farbtiefe, Profil und Framezahl freigeben. Für Photoshop zunächst exportierte Bilder verwenden. |

## Gemeinsame Bedien- und Abnahmeregeln

- Größenmodi umfassen Original, Prozent, Breite, Höhe, genaue Maße und Begrenzungsbox. Boxen unterstützen Einpassen, Auffüllen, Zuschneiden und bewusstes Strecken. Standardmäßig bleiben die Proportionen erhalten. Hochskalieren ist wählbar.
- Der Auftragsplan zeigt Zielpfade, Kollisionen und ungeeignete Formatkombinationen vor dem Schreiben. Bestehende Ziele standardmäßig überspringen. Nur validierte temporäre Dateien als Ergebnis übernehmen.
- Größenänderung, Formatwechsel und Kompression im Bericht getrennt ausweisen. Einzelfehler, Abbruch und Wiederholung anhand eines Stapels prüfen. Erfolgreiche Ausgaben bei Teilfehlern behalten.
- Desktop, CLI und MCP mit demselben Rezept vergleichen. Den Icon Katalog später als optionales Profil mit eigenen Größen und Benennungsregeln ergänzen.
