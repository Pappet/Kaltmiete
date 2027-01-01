# Spieltests

Anleitung für den Spieltest am Ende von M4 (Issue #176): drei zusammenhängende Spieltage, von Hand, in so
vielen Etappen wie nötig.

| Datei | Inhalt |
| --- | --- |
| diese | Vorbereiten, spielen, sichern, Vorlagen für Protokoll und Befund |
| [`checkliste.md`](checkliste.md) | Was gespielt werden muss, und was man an jedem Ort gleich mit ansieht |
| [`gate-m4.md`](gate-m4.md) | Die 12 Kriterien „MVP-Mieter“ mit ihrem Beleg |
| [`vorprobe-2027-01-01.md`](vorprobe-2027-01-01.md) | Vorprobe headless auf den Seeds 1 bis 10: ohne Absturz, keine Erwartung verletzt |
| [`zufallsspieler-2027-01-01.md`](zufallsspieler-2027-01-01.md) | Suche mit wahllosen Eingaben: kein Fehler im Spiel, und wie man selbst sucht |

Alle Befehle laufen im Wurzelverzeichnis des Repositorys. Wo nur ein Befehl steht, gilt er für beide Rechner.
Unter Windows hat noch niemand das Spiel geprüft (`docs/compat.md`); hakt dort ein Befehl, ist das auch ein
Befund.

## 1. Vorbereiten

1. **Stand festhalten.** Bis zum Ende des Spieltests kein `git pull`: Protokolle spielen nur mit demselben
   Programm und Content nach. Spielstände laden danach meist weiter.

   ```text
   git switch main
   git pull
   git rev-parse --short HEAD
   ```

2. **Programme bauen.** Auch `city_headless`, damit beim ersten Befund niemand wartet.

   ```text
   cargo build --release -p city_view
   cargo build --release -p city_headless
   cargo build --release -p city_monitor
   ```

3. **Modelle bauen.** Ohne sie gibt es Kästen und Kapseln, und die Messung zählt nicht.

   | Rechner | Befehl |
   | --- | --- |
   | Notebook | `./scripts/build-assets.sh` |
   | Windows-PC | dasselbe in der Git Bash, nicht in der PowerShell |

   Das braucht Node.js, für die Figuren auch Blender und vier Pakete (`assets/README.md`). Einfacher am PC:
   `assets/props` und `assets/figures` vom Notebook kopieren, beide mit demselben Commit. Was fehlt, nennt
   `city_view` beim Start im Terminal.

## 2. Spielen

```text
cargo run --release -p city_view
```

- **Name:** Nimm „Test“. Er steht in jedem Spielstand und damit im Fehlerpaket, und das Repository ist
  öffentlich.
- **Dauer:** Ein Spieltag dauert bei 1× 1,6 Stunden, drei also knapp fünf. Mit Schlaf und Warten im Zeitraffer
  deutlich weniger.
- **Fertig** ist der Spieltest, wenn du vom Montag 07:00 (Tag 1) bis Donnerstag 07:00 (Tag 4) ohne Absturz und
  ohne Sackgasse gekommen bist.

**Aussteigen und wieder einsteigen**

| | |
| --- | --- |
| Aufhören | Fenster schließen, das speichert. Oder `F10` → „Speichern und beenden“ |
| Weiterspielen | Starten, „Fortsetzen“ |
| Zwischendurch sichern | `F8`, ein Platz je Spiel |
| Zurück zu einem Stand | `F9`; dazu gibt es drei Autosaves, je einen kurz nach 04:00 |

Die Stände liegen hier. Zum Wechseln des Rechners den Ordner des Spiels (`test-1`) kopieren.

| Rechner | Ordner |
| --- | --- |
| Notebook | `~/.local/share/kaltmiete/spielstaende` |
| Windows-PC | `%APPDATA%\Kaltmiete\spielstaende` |

**Die wichtigsten Tasten** (`H` zeigt alle, Einzelheiten in `docs/compat.md`)

| Taste | Wirkung |
| --- | --- |
| `E` `Q` `F` | beginnen, auch Türen und Licht · nächste Zeile · abbrechen |
| `I` `C` `V` | Tasche · nächster Gegenstand darin · ablegen (halten zeigt, wo) |
| `P` | Postfach: Miete, Mängel melden, Nachrichten |
| `R` | warten bis zu einer Uhrzeit; am Bett `E` zum Schlafen mit Wecker |
| `1` `2` `3` | 1×, 5×, 20× · `4` im Schlaf 120× · Leertaste Pause |
| `O` | Autopilot an und aus |
| `Tab` | Beobachter und zurück |
| `F7` | Bildrate und Werte |

## 3. Ein Befund

1. **Pause** mit der Leertaste. Das Fenster offen lassen.
2. **Fehlerpaket** in einem zweiten Terminal packen, mit fortlaufender Nummer. Es enthält den letzten Stand
   und alle Eingaben seitdem (Notiz 0071).

   Notebook:

   ```bash
   stand=$(ls -t ~/.local/share/kaltmiete/spielstaende/*/*.kalt | head -1)
   cargo run --release -p city_headless -- --replay "${stand%.kalt}.jsonl" --package replays/befund_1
   ```

   Windows-PC (PowerShell):

   ```powershell
   $stand = Get-ChildItem "$env:APPDATA\Kaltmiete\spielstaende" -Recurse -Filter *.kalt | Sort-Object LastWriteTime -Descending | Select-Object -First 1
   $log = [IO.Path]::ChangeExtension($stand.FullName, "jsonl")
   cargo run --release -p city_headless -- --replay $log --package replays/befund_1
   ```

3. **Aufschreiben** nach der Vorlage unten, ein Bildschirmfoto dazu.
4. Weiterspielen.

Worauf es ankommt:

- **Vor dem nächsten Speichern oder Laden packen.** Jeder Stand beginnt ein neues Protokoll, und der nächste
  auf demselben Platz überschreibt das alte. Also nicht erst `F8` drücken und nicht erst beenden.
- **Nach einem Absturz** zuerst packen, dann neu starten. Dass die letzte Zeile fehlt, ist in Ordnung.
- **Nach normalem Schließen** gehört der neueste Stand zum Schließen selbst, sein Protokoll ist leer. Dann den
  zweitneuesten nehmen: `head -2 | tail -1` statt `head -1`, in der PowerShell `-Skip 1 -First 1`.
- **Nachspielen auf demselben Rechner,** auf dem der Fehler entstand. Dass Windows und Linux bitgleich
  rechnen, ist ausdrücklich kein Ziel (Projektplan, Regeln für Determinismus, Punkt 12):

  ```text
  cargo run --release -p city_headless -- --replay replays/befund_1/fehler.jsonl
  ```

- **`replays/`** steht in `.gitignore`. Pakete nicht einchecken, sondern ans Issue hängen oder direkt
  weitergeben.
- **Startvorlagen** (`--scenario`) und `--beobachter` schreiben weder Stände noch Protokoll. Dort von Anfang
  an aufzeichnen, `--record replays/vorlage_1.jsonl` anhängen, und danach diese Datei packen. Den Namen darf
  es noch nicht geben.

**Schwere**

| | Bedeutung | Folge |
| --- | --- | --- |
| **A** | Absturz, Sackgasse, verlorene Daten | wird vor dem Gate behoben |
| **B** | falsch oder störend, man kommt weiter | eigenes Issue |
| **C** | Kleinigkeit, Aussehen, Wortlaut | eigenes Issue oder Sammel-Issue |

Sackgasse heißt: Es geht auch mit Warten, Autopilot, Tafel, Jobs oder Notunterkunft nicht mehr weiter.

## 4. Vorlage für das Protokoll

Kopieren nach `docs/playtests/spieltest-JJJJ-MM-TT.md`. Eine Zeile je Etappe.

```markdown
# Spieltest JJJJ-MM-TT

- **Commit:**
- **Rechner:** Windows-PC (RTX 3060) / Notebook
- **Modelle:** Möbel __ von __, Figuren __ von 11 (steht beim Start im Terminal)

| Etappe | Spielzeit von – bis | Echtzeit | Rechner | Was gespielt | Befunde |
| --- | --- | --- | --- | --- | --- |
| 1 | Tag 1 07:00 – | | | | |

## Ergebnis

- Drei Spieltage ohne Absturz und ohne Sackgasse (Kriterium 11): ja / nein
- Fünf Bewohner im Monitor erklärbar (Kriterium 2): ja / nein
- Handprobe Pfand, alle vier Griffe (Kriterium 7): ja / nein
- Eine Schicht aktiv, eine im Autopilot, beide mit Lohn (Kriterium 4): ja / nein
- 60 FPS auf dem Windows-PC (Kriterium 12): Mittel __, kleinstes 1-%-Tief __

## Antworten auf offene Punkte

- Notiz 0000, Frage 0:

## Befunde

(je Befund der Block unten)
```

## 5. Vorlage für einen Befund

```markdown
### Befund 1: kurzer Satz

- **Schwere:** A / B / C
- **Ort und Zeit:** Raum oder Straße, Tag 2 14:30, Tempo 1×, zu Fuß / Beobachter / Autopilot
- **Getan:**
- **Erwartet:**
- **Passiert:**
- **Fehlerpaket:** befund_1, nachgespielt ja / nein
- **Issue:**
```
