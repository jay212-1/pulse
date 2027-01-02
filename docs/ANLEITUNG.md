# Pulse – Anleitung

Pulse prüft vor und während der Show, ob die Technik erreichbar ist und läuft: Pult, Stageboxen,
NDI-Quellen, Art-Net- und sACN-Universen, Tablets, Zuspiel- und Backup-Rechner, Switches. Daraus
wird eine Ampel mit Begründung. Die Prüfungen fragen nur ab und ändern nie etwas an einem Gerät.
Nur auf deinen Klick tut Pulse etwas: Rechner wecken (Abschnitt 4b), Beamer schalten (Abschnitt 4c) und NDI Screen bedienen (Abschnitt 4a).

Die Oberfläche ist englisch. Begriffe aus dem Programm stehen hier in `Code-Schrift`.

## 1. Installieren

- **Über Showtime Suite** (empfohlen): Kachel Pulse, Installieren. Updates bietet der Launcher an.
- **Mac von Hand:** `Pulse-x.y.z.dmg` öffnen und Pulse in den Programme-Ordner ziehen. Beim ersten
  Start Rechtsklick › Öffnen (das Programm ist nicht notarisiert).
- **Windows:** `Pulse-Setup-x.y.z.exe`. Braucht keine Administratorrechte.
- **Linux:** `pulse-x.y.z-linux-x86_64.tar.gz` entpacken und `pulse` starten, oder aus dem
  Quellcode mit `./install.sh`.

**Firewall:** Beim ersten Start fragt macOS (und Windows), ob Pulse eingehende Verbindungen annehmen
darf. Bitte erlauben. Sonst sieht Pulse keine Art-Net-, sACN- und mDNS-Pakete, und die Statusseite
ist vom Handy aus nicht erreichbar. Ping und TCP-Abfragen gehen auch ohne.

## 2. Ein Profil anlegen

Ein Profil (`.pulse`-Datei) beschreibt einen Ort oder eine Show: welche Geräte da sind, wo sie
stehen und was geprüft wird.

1. Startseite: `New profile`, Namen und `Venue or show` eintragen, Ort wählen, `Create profile`.
2. `Inventory`: Geräte hinzufügen (`Add device` oder `Add from preset`). Am schnellsten mit einem Preset, das die passenden Prüfungen
   schon mitbringt. Dann Name, Adresse (IP oder Hostname) und Bereich (`Area`, z. B. FOH, Bühne,
   Licht) eintragen.
3. Für jedes Gerät die Wichtigkeit wählen:
   - `Critical`: fällt es aus, wird die Ampel rot.
   - `Important`: Ausfall macht die Ampel gelb.
   - `Optional`: macht die Ampel höchstens gelb.
4. Speichern mit Cmd+S (Windows/Linux: Strg+S). Änderungen werden außerdem kurz nach der letzten
   Eingabe automatisch gesichert. Geht das nicht (Stick abgezogen, Ordner weg), sagt Pulse das oben
   im Fenster und lässt das Profil offen: mit `File` › `Save as / export…` woanders sichern. Erst ein
   zweites Schließen verwirft die Änderungen.

Öffnen: `Open profile`, `Recent profiles`, Doppelklick auf eine `.pulse`-Datei oder die Datei ins
Fenster ziehen. Lässt sich eine Datei nicht lesen, bleibt das offene Profil offen. Zum Ausprobieren gibt es `Try the demo`: eine erfundene Halle mit simulierten Geräten,
bei denen ab und zu etwas ausfällt. Der `Video PC` schläft dort, bis du ihn weckst, und den
`Stage projector` kannst du schalten.

### Geräte aus Blueprint übernehmen

In Blueprint die Austauschdatei exportieren (`<name>.showtime.json`), dann in Pulse unter
`Inventory` › `Import from Blueprint…`. Pulse übernimmt Name, Ort (als Bereich), Modell und Adresse
und wählt das Preset aus dem Modell. Geräte ohne Adresse kommen ausgeschaltet an, bis eine Adresse
eingetragen ist. Ein zweiter Import ändert nichts doppelt; bekannte Geräte bekommen nur, was ihnen
noch fehlt.

### Geräte finden lassen

`Discovery` sucht im Netz nach Pulten (X32, X Air, Wing), Art-Net-Nodes, Dante- und NDI-Geräten.
Auch Netze ohne DHCP (169.254.x.x) werden abgesucht. Der Ping-Sweep über alle Netze dieses Rechners (oder
eins davon) startet erst, wenn du `Start sweep` klickst. Gefundene Geräte
übernimmst du mit einem Klick ins Inventar.

## 3. Die Presets

| Preset | Was geprüft wird |
|---|---|
| Behringer X32 / Midas M32, X Air / MR, Wing | Ping und Abfrage über OSC (Name, Firmware) |
| Soundcraft Si Impact / Expression / Performer | Ping und TCP 3804 (der HiQnet-Control-Port, mit dem sich ViSi Remote verbindet) |
| Other console | Ping |
| Dante device | Ping und Dante-Ankündigung im Netz |
| NDI source | Ping, NDI-Ankündigung und ihr Port |
| Art-Net node | Ping und Antwort auf ArtPoll |
| Lighting desk (Art-Net) | Ping und Art-Net-Universum 0 (mindestens 20 Bilder pro Sekunde, Konflikte) |
| grandMA3 (Art-Net) | Ping, Antwort auf ArtPoll und Universum 0 (mindestens 20 Bilder pro Sekunde) |
| Lighting desk (sACN) | Ping und sACN-Universum 1 (Bildrate, Priorität) |
| Tablet on Wi-Fi | Ping mit WLAN-Grenzen (mehr Verzögerung erlaubt, Verluste zählen) |
| Show Master computer | Ping und der Zustand von Show Master (Audiodateien, Audiogerät, Aussetzer, Verbindung zum Backup) |
| Show Master backup computer | wie oben, dazu der Vergleich mit dem Hauptrechner |
| Lantern computer | Ping und die Lantern-Ankündigung (mDNS) |
| Network switch | Ping |
| Managed switch (SNMP) | Ping und über SNMP v2c alle Ports: Last, Tempo, Fehler, PoE |
| Show computer with Pulse Agent | Rechnerzustand und laufende Programme über den Agent |
| NDI Screen (NDI on a display) | Ping und NDI Screen: ist das Bild auf dem Display? Quelle und Display wählt man im Detail-Panel |
| Projector (Epson and others, PJLink) | Ping und über PJLink: an oder Standby, Störungen, Lampenstunden, Eingang |
| Wi-Fi access point, Other device | Ping |

Jede Prüfung lässt sich im Inventar anpassen (Port, Universum, Grenzwerte), dazu pro Gerät das Interface.

### Soundcraft Si Impact

Pulse prüft, ob das Pult im Netz antwortet und der Control-Port (TCP 3804) offen ist. Mehr fragt
Pulse beim Si nicht ab. Wenn das Pult rot bleibt: unter `Diagnose` den Port-Test auf 3804 laufen
lassen, und am Pult prüfen, ob die Netzwerk-Fernsteuerung an ist.

### grandMA3

Pulse sieht die MA3 als Art-Net-Gerät (ArtPoll) und misst ein Universum. Stell im Inventar das
Universum ein, das die Konsole wirklich sendet. **Wichtig:** Schickt die MA3 Art-Net per Unicast
direkt an die Nodes, kommen die Pakete nicht bei Pulse an; dann meldet das Universum `no frames`,
obwohl das Licht läuft. Pulse sieht nur Art-Net, das als Broadcast gesendet wird oder an den
Pulse-Rechner geht. In dem Fall die Universums-Prüfung abschalten und nur den Node prüfen, oder in
der MA3 Pulse als zusätzliches Ziel eintragen.

### sACN

sACN läuft über Multicast. Pulse tritt den Gruppen der eingetragenen Universen bei. Senden zwei
Quellen dasselbe Universum mit derselben höchsten Priorität, meldet Pulse einen Konflikt. Eine
Quelle mit niedrigerer Priorität gilt als Backup und ist in Ordnung.

### Switches über SNMP

Für `Managed switch (SNMP)` im Switch SNMP v2c zum Lesen einschalten, die Community (oft `public`)
und die Port-Nummer (ifIndex) im Inventar eintragen. Manche Switches antworten nur bestimmten
Absendern; dann den Pulse-Rechner dort erlauben. Pulse liest nur, es setzt nichts.

Die Prüfung `Switch ports` liest alle 10 Sekunden alle Ports: Last, Tempo, Fehlerzähler und PoE-Leistung.

- Gelb wird es ab 80 % Last (einstellbar), bei neuen Fehlern, bei einer PoE-Störung und wenn die
  PoE-Leistung fast aufgebraucht ist.
- `must have 1 Gbit/s`: Hier die Ports eintragen, die Gigabit brauchen, zum Beispiel `1-8, 24` (Dante, NDI).
  Ist so ein Port aus, meldet die Prüfung einen Ausfall; läuft er nur mit 100 Mbit/s, wird es gelb. Bei allen
  anderen Ports steht 100 Mbit/s nur im Text.
- Die Port-Nummern stehen im Detail-Panel unter den Rohdaten.

### Geräte hinter einem Switch

Im Inventar bei `Behind` den Switch oder Access Point wählen, an dem ein Gerät hängt (mehrere Geräte
markieren geht auch). Fällt der Switch aus, meldet Pulse nur ihn: `Switch FOH: not reachable, 8 devices
behind it`. Die Ampel wird so rot wie vorher, und jede Kachel zeigt weiter ihren eigenen Zustand. In den
ersten Sekunden können die Geräte noch einzeln erscheinen, bis Pulse auch den Switch als ausgefallen
erkennt. Der Switch braucht dafür eine eigene Adresse; ein einfacher Switch ohne Adresse lässt sich nicht
prüfen.

### Show Master, Haupt- und Backup-Rechner

Ab Show Master 1.8.0 sagt das Programm Pulse, wie es ihm geht. Dafür muss in Show Master unter
`Setup` › `Remote` der Fernzugriff an sein; eine PIN braucht Pulse nicht.

- **Rot bzw. gelb** wird es bei fehlenden Audiodateien, ohne Audiogerät, bei Aussetzern (eine Minute lang),
  Fehlern aus dem Pre-flight und wenn die Verbindung zwischen Haupt- und Backup-Rechner fehlt.
- **Backup-Rechner:** Preset `Show Master backup computer`, dann im Inventar bei `backup of` die Adresse des
  Hauptrechners eintragen. Pulse fragt beide und meldet, wenn die Show oder die Version abweicht, das
  Backup nicht als Backup eingerichtet ist oder ihm Dateien fehlen.
- Audiogerät und Fernsteuerungs-Einstellungen zählen nicht zum Vergleich, sie dürfen verschieden sein.
- In Profilen von früher steht noch `TCP 7400`. Das läuft weiter; die neue Prüfung fügst du im Inventar
  mit `Show Master` hinzu.

### Beamer (Epson und andere)

Epson-Beamer mit Netzwerkanschluss sprechen in der Regel PJLink, viele andere Marken auch. Die Prüfung fragt
nur ab. Schalten kannst du den Beamer auf Klick (Abschnitt 4c).

1. Im Netzwerkmenü des Beamers PJLink einschalten. Ist dort ein PJLink-Passwort gesetzt, trägst du es in
   Pulse im Inventar ein. Es steht dann im Klartext im Profil.
2. Damit der Beamer auch im Standby antwortet, muss sein Standby-Modus das Netzwerk anlassen.
3. `must be on` einschalten, wenn Standby während der Show ein Problem ist. Sonst steht nur `in standby` da.

Störungen (Lampe, Temperatur, Lüfter, Filter, Abdeckung) melden sich immer. Ein stummgeschaltetes Bild
(`picture muted`) steht nur im Text.

### Timecode

Pulse hört den Timecode mit und prüft Framerate, Geschwindigkeit, Aussetzer und Sprünge.

- **MTC:** Preset `Timecode: MTC over the network`, Adresse = Rechner, der den Timecode sendet. Pulse
  tritt dort der RTP-MIDI-Sitzung bei (Port 5004) und hört nur zu. In Show Master muss RTP-MIDI an
  sein und der MTC-Ausgang auf das Netzwerk zeigen.
- **LTC:** Preset `Timecode: LTC on an audio input`, dann im Inventar Audioeingang und Kanal wählen.
  macOS fragt beim ersten Mal nach dem Mikrofon.
- `frame rate`: Läuft der Timecode mit einer anderen Rate, wird es gelb.
- `must run`: Ein gestoppter Timecode ist dann ein Ausfall. Ohne den Haken steht nur `stopped at …` da.
- **Aussetzer** (Stille, danach weiter an der richtigen Stelle) machen eine Minute lang gelb.
  **Sprünge** (Loops in der Show) stehen nur im Text. Beides steht mit Position im Event log.

## 4. Pulse Agent für Show-Rechner

Der Agent ist ein kleines Programm für Zuspiel-, Backup- und Medienrechner. Pulse fragt ihn, wie
es dem Rechner geht: CPU, Speicher, freier Plattenplatz und ob die Show-Programme laufen.

1. Das passende Paket aus den Downloads holen: `pulse-agent-x.y.z-macos.zip`,
   `pulse-agent-x.y.z-windows-x86_64.zip` oder `pulse-agent-x.y.z-x86_64-linux.tar.gz`.
2. Entpacken und `pulse-agent` starten (Mac: beim ersten Mal Rechtsklick › Öffnen; die Firewall
   fragt, bitte erlauben). Er hört auf TCP 7471.
3. In Pulse das Gerät mit dem Preset `Show computer with Pulse Agent` anlegen, die Adresse und die
   Programme eintragen, die laufen müssen (z. B. `QLab, Ableton Live`).

Lantern, Maestro und Beamweave (ab 1.2.0) sagen dem Agent auf demselben Rechner außerdem, welche Show
offen ist, ob sie live läuft und was gerade nicht geht, zum Beispiel eine fehlende Datei. Das Gerät wird
dann gelb. Der Agent muss dafür unter demselben Benutzer laufen wie die Programme.

Läuft ein Programm nicht oder antwortet der Agent nicht, wird das Gerät rot. Wird die Platte voll
(Standard: unter 5 GB frei), ist die CPU dauerhaft ausgelastet oder der Speicher knapp, wird es gelb.
Von Hand prüfen: im Browser `http://<adresse>:7471/status` öffnen. Wie der Agent beim Anmelden von
selbst startet, steht in der `README.txt` im Paket.

## 4a. NDI Screen: eine NDI-Quelle auf einem Display

NDI Screen ist ein winziges Programm ohne Oberfläche (eigenes Repository `jay212-1/ndi-screen`). Es
zeigt eine NDI-Quelle im Vollbild auf einem Display des Rechners, z. B. für einen Beamer oder einen
Bühnenmonitor. Bedient wird es nur aus Pulse.

1. Auf dem Rechner die NDI Tools (ndi.video) installieren und `ndi-screen` starten. Mit
   `ndi-screen --autostart on` startet es bei jeder Anmeldung (Mac: auch wieder, falls es endet).
   Die Firewall muss TCP 7472 erlauben.
2. In Pulse das Gerät mit dem Preset `NDI Screen (NDI on a display)` und der Adresse des Rechners
   anlegen.
3. Im Detail-Panel des Geräts, Karte `NDI Screen`: unter `Source` die Quelle wählen (die Liste zeigt,
   was der Rechner im Netz sieht), unter `Display` den Ausgang (`Automatic`: das letzte Display, das
   nicht das Hauptdisplay ist), unter `Picture` Fit (schwarze Balken), Fill (beschnitten) oder
   Stretch. `Test pattern` zeigt Farbbalken, um das richtige Display zu finden; `Output` aus gibt
   das Display wieder frei.

Jede Wahl geht sofort an den Rechner, er merkt sie sich auch über einen Neustart. Rot wird das Gerät,
wenn das Display schwarz bleibt: keine Quelle gewählt, kein Signal, Quelle nicht im Netz, Display
nicht angeschlossen oder NDI-Runtime fehlt. Gelb: Testbild an, Ausgang aus, oder weniger Bilder als
die Quelle sendet. Von Hand prüfen: `http://<adresse>:7472/status` im Browser.

## 4b. Rechner über das Netz wecken

Pulse kann Rechner einschalten, die aus sind oder schlafen (Wake-on-LAN). Dafür braucht das Gerät seine
MAC-Adresse:

- Im Inventar bei `MAC` eintragen, oder übernehmen: Hat der Rechner einmal geantwortet, zeigt Pulse die
  Adresse aus dem Netz (`The network shows …`), `Use this MAC` trägt sie ein. Das geht nur im selben Netz.
- **Am Rechner selbst** muss Wake-on-LAN an sein: im BIOS/UEFI (oft „Wake on LAN“ oder „Power on by PCI-E“)
  und im System (Windows: Eigenschaften der Netzwerkkarte, Energieverwaltung; Mac: Systemeinstellungen,
  „Ruhezustand bei Netzwerkzugriff beenden“, weckt nur aus dem Ruhezustand). Er braucht Strom und ein
  Netzwerkkabel, über WLAN klappt es selten.

Wecken kannst du an vier Stellen:

- `Wake` in den Details eines Geräts (Karte `Wake over the network`), auch unter `Diagnose`.
- Für einen Bereich: unter `Monitor` der Knopf mit dem Ein/Aus-Symbol neben dem Bereichsnamen, `Wake computers`.
- Für mehrere Geräte: im `Inventory` ankreuzen, dann `Wake` unter `Do now`.
- Für alle: `Wake all` oben auf der Monitor-Seite. Der Knopf erscheint, sobald ein Gerät eine MAC-Adresse hat.

Bei mehreren Geräten weckt Pulse nur die, die nicht antworten. Danach steht in den Details und auf der Kachel
`waking…`, bis der Rechner antwortet. Kommt nach 3 Minuten nichts, sagt Pulse, woran es liegen kann.

Im Modus `Show` ist das Wecken gesperrt. Von selbst weckt Pulse nie etwas. Jedes Wecken und sein Ergebnis
stehen im `Event log` und in der `Show history`.

## 4c. Beamer schalten

Beamer mit einer PJLink-Prüfung kannst du aus Pulse schalten. Bei einem Gerät steht in den Details die Karte
`Projector`:

- `Power on` und `Power off…`. Vor dem Ausschalten fragt Pulse jedes Mal nach.
- `Picture off` und `Picture on`: Bild (und Ton) stumm, der Beamer bleibt an (AV-Mute, Shutter).
- `Input`: der Eingang, falls der Beamer seine Eingänge nennt.

Für einen Bereich geht dasselbe unter `Monitor` über den Knopf mit dem Ein/Aus-Symbol neben dem Bereichsnamen, für
mehrere angekreuzte Geräte im `Inventory` unter `Do now`. Die Rückfrage nennt dann alle Beamer beim Namen.

Beim Aufwärmen und Abkühlen nimmt ein Beamer keine Befehle an. Pulse zeigt das an und schickt nichts.
Jeder Befehl geht genau einmal raus. Lehnt der Beamer ihn ab, steht der Grund da, und du entscheidest.

**Absichtlich aus ist keine Störung.** Ein mit Pulse ausgeschalteter Beamer wird grau (`off on purpose`) und
färbt die Ampel nicht, auch mit `must be on` und auch, wenn er im Standby gar nicht mehr antwortet. Das gilt:

- bis er wieder eingeschaltet wird, mit Pulse oder mit der Fernbedienung. Zum Aufwärmen hat er 3 Minuten, danach
  wird er wieder normal bewertet.
- nicht für Störungen, die er selbst meldet (Lampe, Temperatur ...): Die zählen weiter.
- nicht über einen Neustart von Pulse oder ein neu geöffnetes Profil hinweg.

Schaltest du den Beamer mit der Fernbedienung aus, weiß Pulse nichts davon: Mit `must be on` wird er rot.

Im Modus `Show` ist das Schalten gesperrt. Jeder Befehl und sein Ergebnis stehen im `Event log` und in der
`Show history`.

## 5. Vor der Show: Check

Oben stehen die drei Modi `Check`, `Show` und `Diagnose`; der gewählte ist türkis gefüllt. `Check` ist
zum Einrichten und Prüfen.

Türkis ist die Farbe von Pulse und heißt nur „gewählt“ oder „hier klicken“. Ein Zustand steht immer in
einem eigenen Block mit Symbol: grüner Haken im Kreis, gelbes Dreieck, rotes Quadrat mit Kreuz, grauer
Ring mit Strich (unbekannt).

- `Monitor`: die große Ampel mit Begründung, darunter jedes Gerät als Kachel. Links in der Kachel steht
  der Zustand: voll gefüllt bei einem offenen Problem, blass bei allem, was in Ordnung oder quittiert
  ist. Sortieren nach Bereich, Problemen oder Name, `Problems only` zeigt nur Probleme. Klick auf eine
  Kachel öffnet die Details; Klick auf einen Bereich links zeigt nur diesen.
- `Pre-show check`: `Start pre-show check` lässt jede Prüfung einmal laufen, auch während du eine andere
  Seite ansiehst. Bekannte Probleme quittierst du mit `Known` (sie bleiben im Bericht). Dann `Your name` eintragen und
  `Technology released`. Der Bericht wird als HTML und CSV gespeichert (`Open report`,
  `Show in folder`).
- `Event log`: alles, was passiert ist, mit Uhrzeit (und Datum, wenn es nicht heute war); als CSV exportierbar.

**Quittieren:** In den Details eines Geräts `Acknowledge`. Ein quittiertes Problem zählt nicht mehr
für die Ampel, bis das Gerät wieder in Ordnung war. Wird es schlimmer (aus einer Warnung ein Ausfall),
meldet es sich wieder. So bleibt die Ampel aussagekräftig, wenn ein
bekanntes Problem nicht behoben werden kann.

## 6. Während der Show: Show

`Show` ist ruhig: nur die Ampel, die Bereiche und, wenn etwas ist, die Probleme groß. Keine Dialoge. Probleme,
die noch nicht quittiert sind, blinken langsam. `Sound on new problems` spielt zusätzlich einen Ton. `Light window` öffnet
die Ampel als eigenes Fenster, z. B. für einen zweiten Bildschirm (`F`: Vollbild): links der gefüllte
Block mit dem Symbol, daneben das Wort und die Gründe.

Die Ampel:

- **Grün** (`ALL OK`): alles antwortet wie erwartet.
- **Gelb** (`WARNING`): etwas ist auffällig (Verluste, lange Antwortzeiten, niedrige Bildrate,
  ein wichtiges Gerät fehlt), die Show läuft aber.
- **Grau** (`NO DATA`): es gibt noch keine Ergebnisse.
- **Rot** (`DOWN`): ein kritisches Gerät oder eine kritische Prüfung ist ausgefallen.

Pulse wartet ein paar Prüfungen ab, bevor es die Farbe wechselt, damit ein einzelnes verlorenes
Paket nicht gleich Alarm macht. Ein Gerät, das ständig zwischen gut und schlecht wechselt, wird
als `flapping` gemeldet.

## 7. Wenn etwas nicht stimmt: Diagnose

`Diagnose` zeigt ein Gerät genau: Graphen für Antwortzeit und Verluste, die Rohdaten der letzten
Prüfungen und Hinweise in einfachen Worten (z. B. „antwortet auf Ping, aber der Port ist zu“).
Dazu ein Port-Test und Traceroute.

Typische Ursachen:

- **Alles rot auf einmal:** falsches Netz oder falsches Interface. Hat der Rechner mehrere
  Netzwerke (z. B. WLAN und Show-Netz), im Inventar beim Gerät das `Interface` festlegen.
- **Ping geht, Port nicht:** Gerät läuft, aber der Dienst ist aus oder eine Firewall blockt.
- **Art-Net/sACN ohne Bilder:** Konsole sendet nicht, anderes Universum, Unicast (siehe grandMA3)
  oder die Firewall des Pulse-Rechners blockt.

## 7a. Nach der Show: Show history

Pulse schreibt bei jedem gespeicherten Profil automatisch mit: jede Statusänderung, jedes Ereignis und
alle Messwerte (zusammengefasst je 10 Sekunden). Die Dateien liegen neben dem Profil im Ordner
`Recordings`; jedes Öffnen des Profils beginnt eine neue. Es wird laufend gesichert; auch nach einem
Absturz ist alles bis auf die letzten Sekunden da. Unter einer Minute entsteht keine Datei, und Pulse
behält die neuesten 100 Aufnahmen (ältere löscht es).

Unter `Show history`:

- Oben die Ampel, darunter eine Zeile pro Gerät. Rechts steht, wie lange es rot war. Türkise Striche sind
  Bemerkungen und Quittierungen.
- Mausrad über den Balken zoomt, Ziehen verschiebt, `Whole show` zeigt wieder alles.
- Klick auf ein Gerät zeigt seine Messwerte und nur seine Ereignisse.
- `Problems only` blendet alles aus, was im gezeigten Zeitraum durchgehend grün war.
- `Export CSV…` speichert die Ereignisse als Tabelle.

## 8. Statusseite fürs Handy

Unten in der Statusleiste `Status page` einschalten. Pulse zeigt dann die Adresse an, z. B.
`http://192.168.1.20:7470`. Diese Adresse im Handy-Browser öffnen (gleiches Netz). Die Seite zeigt
die Ampel, die Probleme und alle Geräte, aktualisiert sich alle zwei Sekunden und kann nichts
verändern. Antwortet Pulse nicht mehr, wird die Ampel dort grau (`NO CONNECTION`), und die Seite sagt,
von wann die Angaben darunter sind. Standardmäßig ist sie aus. Beim ersten Einschalten fragt die Firewall des Rechners.

## 9. Gut zu wissen

- Pulse schickt Broadcasts und den Ping-Sweep nur, wenn die `Discovery`-Seite offen ist oder du es
  bestätigt hast. Im Normalbetrieb erzeugt Pulse wenig Netzlast (gemessen: etwa 3 kB/s bei 100
  Geräten).
- Ping funktioniert ohne Administratorrechte. Wo das System es nicht erlaubt (manche Linux-
  Systeme), prüft Pulse stattdessen per TCP.
- Tastenkürzel: Cmd/Strg+N neues Profil, Cmd/Strg+O öffnen, Cmd/Strg+S speichern.
