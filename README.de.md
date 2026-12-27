# TrashSweeper

[English](README.md) · [Linux-Downloads](https://github.com/SatsuyaSystems/TrashSweeper/releases/latest)

TrashSweeper ist eine native Linux-Anwendung zum Prüfen von App-Überresten, Caches und ungenutzten Paketabhängigkeiten. Die Oberfläche unterstützt Deutsch und Englisch, helle und dunkle Darstellung sowie Wayland und X11.

![Übersicht mit Beispieldaten aus dem Slint-Test](docs/uebersicht.png)

[Ergebnisliste mit Testdaten](docs/ergebnisse.png) · [Kompaktes Fenster im dunklen Design](docs/compact-dark.png)

## Starten

Ein vorhandenes Release lässt sich im Projektverzeichnis direkt als normaler Benutzer starten.

```sh
./target/release/trashsweeper
```

Zum Bauen werden eine aktuelle stabile Rust-Toolchain ab 1.95, Cargo, ein C-Linker, pkg-config und die Fontconfig-Entwicklungsdateien benötigt. Für die Oberfläche nutzt Slint das Winit-Backend mit Software-Rendering. Empfohlen wird Noto Sans. Unter Debian und Ubuntu heißen die zugehörigen Systempakete unter anderem `build-essential`, `pkg-config`, `libfontconfig1-dev`, `libxkbcommon0` und `fonts-noto-core`.

```sh
cargo build --workspace --release --locked
cargo run --release --locked -p cleantrace-ui --bin trashsweeper
```

Die GUI verweigert den Start als root. Die Pfadprüfung benötigt Linux mit [openat2](https://man7.org/linux/man-pages/man2/openat2.2.html). Die externen Inventarabfragen laufen mit einem Schreibverbot über [Landlock](https://man7.org/linux/man-pages/man7/landlock.7.html) ab ABI 3. Fehlt diese Funktion oder benötigt ein Werkzeug Schreibzugriff, meldet TrashSweeper den Ausfall unter **Hinweise**. Aus einer gescheiterten Abfrage wird kein Deinstallationsnachweis abgeleitet.

### Optionaler Eintrag im Anwendungsmenü

Die folgenden Befehle installieren das erstellte Release im eigenen Konto. Der Suchpfad der Sitzung muss `~/.local/bin` enthalten.

```sh
install -Dm755 target/release/trashsweeper "$HOME/.local/bin/trashsweeper"
install -Dm644 crates/cleantrace-ui/ui/icons/mark.svg "$HOME/.local/share/icons/hicolor/scalable/apps/trashsweeper.svg"
install -Dm644 packaging/trashsweeper.desktop "$HOME/.local/share/applications/trashsweeper.desktop"
```

## Benutzung

1. **Scan starten** prüft die installierten Anwendungen und anschließend die Daten im Home-Verzeichnis. Ein Abbruch verwirft den laufenden Scan.
2. **App-Überreste** enthält auch installierte, geschützte und unbekannte Einträge zur Kontrolle. **Cache-Bereinigung** zeigt die separaten Cache-Funde. Suche, Statusfilter und Sortierung lassen sich kombinieren.
3. Ein Klick auf eine Zeile öffnet die Details mit Pfad, Methode, Bewertung, Änderungsdatum, Dateianzahl und Begründung. Für Ordner werden bis zu acht direkte Einträge angezeigt. Bei geeigneten unveränderten Textdateien liest die Detailansicht höchstens 4 KiB. Geschützte Inhalte werden ausgelassen. Bei fehlendem Systemicon erscheint ein farbiges Initial.
4. Über **Ausschließen** wird ein Pfad dauerhaft übersprungen. In **Einstellungen** lässt sich der Ausschluss wieder aufheben. Ein neuer Scan nimmt den Pfad wieder auf.
5. Die Auswahl ist anfangs leer. Vor dem Verschieben zeigt der Dialog alle ausgewählten Pfade an, auch wenn ein Filter einzelne Zeilen ausblendet. Betroffene Programme vorher schließen.
6. **Papierkorb** stellt eigene Verschiebungen am ursprünglichen Ort wieder her. Ein bestehender Zielpfad wird niemals überschrieben. Erst das Leeren des Systempapierkorbs im Dateimanager gibt Speicher frei.
7. **Verwaiste Pakete** zeigt Kandidaten des lokalen Paketmanagers. Jede Entfernung erfordert eine eigene Bestätigung, eine aktuelle Abhängigkeitsprüfung und eine Autorisierung über `pkexec`. Die GUI behält ihre Benutzerrechte. Paketentfernungen sind systemweit und können nicht über den Papierkorb rückgängig gemacht werden.

**F5** startet einen Scan. **Strg+1** bis **Strg+7** wechseln die Seite. **Esc** schließt einen Dialog, bricht den Scan ab oder hebt eine Auswahl auf.

## Was wird erkannt?

Der Scanner untersucht direkte Einträge aus `~/.config`, `~/.cache`, `~/.local/share`, `~/.local/state`, `~/.local/bin`, `~/.var/app`, `~/snap` und versteckte Ordner direkt unter `~`. Er traversiert die zugelassenen Teilbäume mit höchstens vier Rayon-Threads. Der Speicherwert zählt belegte Blöcke regulärer Dateien. Verzeichniseinträge, symbolische Links und mehrfach hart verlinkte Dateien tragen nichts zur Schätzung bei. Für absichtlich ausgelassene oder unvollständig lesbare Bäume steht ein Gedankenstrich.

Die Konfidenz bewertet die **Zuordnung zur Kategorie**. Auch eindeutig zugeordnete Überreste können Dokumente oder andere unersetzliche Daten enthalten.

| Kategorie | Auslöser | Konfidenz |
| --- | --- | --- |
| Geschützt | Sensibles Verzeichnis, lokales Programm, unvollständiger Zugriff oder spezielle Datei | 100 % für die Sperre |
| Installiert | Passendes Paket, ausführbare Datei, Desktop-Eintrag, AppImage oder lokale Installation | 80 oder 98 % |
| Verwaist | Deinstallation in Paketstatus oder Protokoll und kein passender Installationshinweis | 91 %, ab 90 Tagen 98 % |
| Möglicherweise verwaist | Plausible Sandbox-ID bei erfolgreicher Abfrage oder bekannte App mit mindestens 90 Tagen Inaktivität | 55 bis 80 % |
| Unbekannt | Keine ausreichenden Indizien | 0 % |

Außerhalb des Caches sind nur die beiden Kategorien für verwaiste Daten auswählbar. Im Cache lassen sich auch nicht zugeordnete oder noch installierte Apps manuell auswählen. Gesperrte Pfade bleiben in jedem Fall gesperrt. Die 90 Tage beziehen sich auf die letzte festgestellte Änderung im Teilbaum. Die Zuordnung ist heuristisch. Portable Installationen an ungeprüften Orten, untypische Namen und fehlende Paketprotokolle können die Erkennung einschränken.

### Datenquellen

- **[Pacman](https://man.archlinux.org/man/pacman.8.en)** liefert den Bestand, Fremdpakete und ungenutzte Abhängigkeiten über `-Qq`, `-Qmq` und `-Qdtq`. Fremdpakete können aus dem AUR stammen. Zusätzlich wird das aktuelle Pacman-Protokoll ausgewertet.
- **DPKG und [APT](https://manpages.debian.org/stable/apt/apt-get.8.en.html)** liefern Paketstatus, verbliebene Konfigurationen und die Simulation von `autoremove`. Die Simulation arbeitet nur mit dem installierten Paketbestand. Das aktuelle DPKG-Protokoll ergänzt den Status.
- **RPM und [DNF](https://dnf5.readthedocs.io/en/latest/commands/repoquery.8.html)** nutzen die RPM-Datenbank und `repoquery --unneeded` im Cache-Modus. Vor einer Entfernung läuft eine Testtransaktion.
- **Flatpak und Snap** werden über die App-Liste und, soweit verfügbar, den Flatpak-Verlauf sowie Snap-Revisionsdaten oder `snap list` erkannt.
- **AppImages, Desktop-Dateien, PATH und manuelle Installationen** werden anhand von Dateinamen, Desktop-Metadaten und typischen Installationsorten wie `/opt`, `/usr/local/bin`, `~/Applications`, `~/AppImages`, `~/Downloads` und `~/.local/opt` zugeordnet. Desktop-Dateien und AppImages werden dabei nicht ausgeführt.

## Sicherheit und lokale Daten

- Die Anwendung startet keine automatische Bereinigung. Der Scan legt keine Einstellungen und kein Scanprotokoll an. Es gibt keine Telemetrie.
- Verzeichniszugriffe verwenden Dateideskriptoren. Symbolische Links werden nicht verfolgt. Beim Verschieben eines Ordners bleiben darin enthaltene Verknüpfungen als Verknüpfungen erhalten.
- Vor der Aktion werden Wurzel, Ausschlüsse, Besitz, Gerät, Inode und der Zustand des Teilbaums erneut geprüft. Ein veränderter Eintrag wird zurückgewiesen. Die Prüfung umfasst Metadaten und ersetzt kein Backup.
- TrashSweeper verwendet das [FreeDesktop-Papierkorbformat](https://specifications.freedesktop.org/trash-spec/latest/). Es verschiebt innerhalb desselben Dateisystems nach `$XDG_DATA_HOME/Trash`, üblicherweise `~/.local/share/Trash`. Ein ausgelagerter Papierkorb außerhalb des Home-Verzeichnisses, Mount-Grenzen, fehlende Berechtigungen oder verlinkte Pfadkomponenten können die Aktion blockieren. Es gibt keinen Kopier- oder Löschfallback.
- Der Verlauf liegt in `~/.local/state/trashsweeper/history.jsonl`. Er enthält Originalpfade, Zeit, Ergebnis und gegebenenfalls Fehlermeldungen. Vor jedem Eingriff wird ein Starteintrag synchronisiert. Scheitert diese Protokollierung, unterbleibt der Eingriff. Der Verlauf und die zugehörige `.trashinfo` werden für die Wiederherstellung benötigt.
- Sprache, Design und Ausschlüsse liegen in `~/.config/trashsweeper/settings.json`. Änderungen werden atomar gespeichert.
- Externe Befehle erhalten getrennte Argumente. Der Dateimanager wird über `xdg-open` für einen Ordner gestartet. Für eine Paketaktion wird nach erneuter Prüfung genau ein Paket an DPKG, Pacman oder RPM übergeben.

## Workspace und Tests

| Crate | Aufgabe |
| --- | --- |
| `cleantrace-core` | Lesende Dateizugriffe, Aliasregeln, Klassifizierung, parallele Analyse |
| `cleantrace-packages` | Inventar, Paketabfragen, Transaktionsprüfung und einzelne Paketaktionen |
| `cleantrace-storage` | Serde-Einstellungen und Ereignisjournal |
| `cleantrace-cleaner` | Erneute Pfadprüfung, Papierkorb und Wiederherstellung |
| `cleantrace-ui` | Slint-Komponenten, Lokalisierung, Tokio-Aufgaben und GUI-Tests |

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p cleantrace-packages host_inventory -- --ignored --nocapture
```

Die Tests für Dateivorgänge verwenden temporäre Verzeichnisse. Der letzte Befehl überprüft gesondert die verfügbaren Paketmanager des laufenden Systems mit Lesezugriff. Kein Test entfernt Systempakete. Für PNG-Vorschauen aus dem Slint-Renderer kann beim GUI-Test die Variable `TRASHSWEEPER_PREVIEWS` auf ein vorhandenes Ausgabeverzeichnis zeigen.
