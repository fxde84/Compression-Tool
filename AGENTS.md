# Projektanweisungen für FX Compress & Convert

- Lies zu Beginn jedes neuen Chats im Projektordner die Datei `uebergabe-bildkompression.md`. Sie enthält den Entwicklungsauftrag und die Abnahmekriterien.
- Entwickle die App als eigenständiges Werkzeug für Bildkompression und Stapelverarbeitung. Der Icon Katalog ist ein optionales Beispielprofil. Die Wahl von Rust und Tauri ist in der [Technikempfehlung](docs/technikempfehlung.md) dokumentiert.
- Richte Git und GitHub zu Projektbeginn ein und pflege das zugehörige Repository bei abgeschlossenen Änderungen. Orientiere dich dabei an Abschnitt 8 der Übergabe.
- Prüfe vor Änderungen und erneut vor dem Zusammenführen, welche Arbeitskopien und Zweige in Gebrauch sind. Gleiche lokale Änderungen mit dem gemeinsamen Git-Stand ab. Bei parallelen Chats einen eigenen Zweig, eine eigene Arbeitskopie und einen getrennten Build-Ordner verwenden. Änderungen anderer Chats über Git zusammenführen und gemeinsam testen.
- Bringe jede Änderung an `main`, auch eine reine Dokumentationsänderung, über einen Arbeitszweig und einen Pull Request ein. GitHub verlangt dafür 0 Review-Freigaben. Force-Pushes auf `main` und das Löschen des Zweigs sind gesperrt.
- Erkläre Flo kurz, was sich im konkreten Pull Request prüfen lässt, und frage, ob du ihn öffnen sollst. Ein „Ja“ genügt. Öffne einen Pull Request, auch als Entwurf, erst nach dieser Bestätigung oder auf Flos ausdrücklichen Wunsch.
- Halte bestätigte Entscheidungen im Projekt fest und prüfe umgesetzte Funktionen anhand der Abnahmekriterien aus der Übergabe.
- Führe die Kurztests und die zur Änderung passenden Integrationstests lokal aus. Der vollständige GitHub-Build für Windows und Linux startet ausschließlich manuell (`workflow_dispatch`). Starte ihn bei Bedarf auf GitHub unter **Actions → Build und Abnahme → Run workflow** für den gewünschten Zweig.
