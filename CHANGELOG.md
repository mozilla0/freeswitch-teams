# Changelog

Alle nennenswerten Änderungen an diesem Projekt. Format nach [Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionierung nach [SemVer](https://semver.org/lang/de/).

## [0.17.1] – 2026-12-23

### Geändert

- Der Knopf «Test-Mail senden» steht neu in den Einstellungen direkt unter «Absender der Warnungen» statt unter Übersicht › Aktionen

## [0.17.0] – 2026-12-23

### Neu

- Knopf «Test-Mail senden» unter Übersicht › Aktionen: verschickt eine Test-Mail an «Warnungen per E-Mail an» und zeigt sofort, ob Einstellungen und Senderecht stimmen

## [0.16.3] – 2026-12-23

### Behoben

- Kein Ton von Teams bei Anrufen aus Teams (seit 0.16.0): Der Schutz vor RTP-Übernahme galt auch für die Teams-Seite. Dort wählt ICE die Medienadresse, die vom SDP abweichen kann; der SBC verwarf deshalb die Sprache von Teams. `RTP_AUTO_ADJUST` gilt neu nur für die Provider-Seite; auf der Teams-Seite schützen ICE und SRTP

## [0.16.2] – 2026-12-23

### Behoben

- `deploy/ops.sh audit`: Die SSH-Prüfung meldete Passwort-Anmeldung, wenn `sshd -T` nicht lief (z. B. bei Socket-Aktivierung ohne offene Sitzung). Neu liest sie dann die Konfigurationsdateien in derselben Reihenfolge wie sshd

## [0.16.1] – 2026-12-23

### Behoben

- `scripts/firewall.sh --print`: Waren die Provider-Netze in der Weboberfläche gesetzt, landete ein Hinweistext in der Ausgabe und damit in der dauerhaften Regeldatei; nftables hätte sie beim nächsten Systemstart nicht laden können. Der Hinweis geht neu auf stderr
- `deploy/ops.sh audit`: Lauscht die Weboberfläche auf einer privaten Adresse (z. B. der Docker-Bridge für den Reverse Proxy), gilt das nicht mehr als Warnung

## [0.16.0] – 2026-12-23

### Neu

- Warnung bei abgewiesenen Anrufen: Weist der Missbrauchsschutz mehr Anrufe pro Stunde ab als `ABUSE_ALERT_PER_HOUR` (Standard 5), zeigt die Übersicht eine Warnung mit dem häufigsten Absender und das Log einen Eintrag. Gezählt werden Mehrwertnummern, gesperrte Vorwahlen, nicht erlaubte Länder, erreichte Grenzen gleichzeitiger Gespräche und unbekannte Zielnummern vom Provider
- Abgewiesene Anrufe stehen im Verlauf mit Grund («Gesperrt: Land», «Gesperrt: Grenze Benutzer» …), neuer Filter «Gesperrt», Grund auch im CSV-Export
- Warnungen per E-Mail (`ALERT_MAIL_TO`, `ALERT_MAIL_FROM`) über Microsoft Graph, beim Eintreten und danach höchstens stündlich; Senderecht nur für das Absenderpostfach (README «Warnungen per E-Mail»)
- Übersicht warnt, wenn die erlaubten Provider-Netze leer sind oder der Schutz vor RTP-Übernahme ausgeschaltet ist
- `deploy/ops.sh audit`: Sicherheitsprüfung ohne Anzeige von Werten (FreeSWITCH- und Image-Version gegenüber der neuesten, Provider-Netze, RTP-Schutz, TLS-Prüfung, Länderfreigabe, Client-Secret, Rechte der .env, Event Socket, Firewall, SSH). `status` zeigt die Warnungen daraus
- `deploy/ops.sh logs [zeilen]`: letzte Zeilen ohne Farben und ohne Nachfolgen, für Skripte und Fernwartung
- Host-Firewall: `PROVIDER_MEDIA_CIDRS` beschränkt den RTP-Bereich auf Microsoft und die Server des Providers
- GitHub Action baut die Images jeden Montag ohne Cache neu (Sicherheitsupdates von Debian) und legt ein Issue an, sobald eine neue FreeSWITCH-Version erscheint

### Geändert

- `deploy/ops.sh` führt git als Besitzer des Repos aus, auch wenn es als root läuft (z. B. aus der Fernwartung); ein fehlgeschlagenes `git pull` bricht das Update nicht mehr ab, die Images werden trotzdem aktualisiert
- `scripts/firewall.sh` übernimmt in der Weboberfläche geänderte Provider-Netze, prüft alle Netze und Ports vor dem Laden und fasst überlappende Netze zusammen. `deploy/ops.sh update` lädt eine eingerichtete Firewall nach dem Update neu

### Sicherheit

- Schutz vor RTP-Übernahme (RTP Bleed/Inject, CVE-2026-119293): Neu nimmt der SBC Sprachpakete während des Verbindungsaufbaus nur von der Adresse aus dem SDP an und verwirft Pakete fremder Quellen (`RTP_AUTO_ADJUST=safe`, Standard). `off` lernt die Adresse nie um, `on` stellt das alte Verhalten von FreeSWITCH wieder her (nur für Gegenstellen hinter NAT)

## [0.15.2] – 2026-12-23

### Behoben

- Start ohne Netz: War nach einem Neustart des Servers das Netz noch nicht bereit (z. B. DHCP verzögert), blieben Teams- und Provider-Verbindung unten, bis der Container von Hand neu gestartet wurde. FreeSWITCH startet neu erst, wenn eine Standardroute besteht und DNS funktioniert. Dauert das länger als 60 Sekunden (`NETWORK_WAIT_SECONDS`), startet Docker den Container neu

## [0.15.1] – 2026-12-21

### Behoben

- Seite «Version»: Die Versionen 0.13.0, 0.12.1 und 0.11.0 fehlten, weil ihre Köpfe im Changelog verloren gegangen waren; ihre Änderungen erschienen bei der Version darüber. Ein Test prüft neu jeden Versionskopf

## [0.15.0] – 2026-12-18

### Neu

- Weboberfläche in Deutsch, Englisch, Französisch und Italienisch, Sprachwahl unten in der Seitenleiste und auf der Anmeldeseite (Vorgabe aus dem Browser, Wahl bleibt gespeichert). Einstellungen samt Erklärungen, Meldungen des Servers und CSV-Export sind übersetzt.

## [0.14.1] – 2026-12-18

### Behoben

- Weiterleitung aus Teams an einen Teams-Benutzer (z. B. durch einen Bot oder eine Vermittlung): Teams schickt dabei ein REFER ohne Benutzerteil im Refer-To. FreeSWITCH bestätigte es mit 202, führte es aber nie aus; der Anruf blieb stumm, bis Teams mit 481 abbrach. FreeSWITCH ist dafür gepatcht, der Kontext `refer` nimmt Ziele mit und ohne Benutzerteil an

## [0.14.0] – 2026-12-18

### Neu

- Aufzeichnung per Tastenkombination nur für Mitglieder einer Entra-Gruppe («Tastenkombination erlaubt für»). Die Weboberfläche liest Mitglieder und Teams-Nummern alle 10 Minuten über Microsoft Graph (mit Zertifikat) und gibt FreeSWITCH die erlaubten Nummern ohne Neustart weiter
- Ablage der Aufnahmen in SharePoint («Ablage in SharePoint»): Upload per Graph in die Bibliothek «Aufzeichnungen» mit Metadaten; der beteiligte Teams-Benutzer erhält Leserecht auf seine Aufnahme
- `scripts/sharepoint-setup.ps1` richtet Site, Bibliothek, Spalten, Berechtigungen und den Zugriff der App (Sites.Selected) ein
- Übersicht: Aufzeichnungsziel (SharePoint oder Webhook) und Fehler von Microsoft Graph

## [0.13.0] – 2026-12-18

### Neu

- Aufzeichnung per Tastenkombination: Ist «Aufzeichnung per Tastenkombination» gesetzt (z. B. 8), startet ein Teams-Benutzer mit * und der Ziffer im Wählfeld die Aufzeichnung selbst. Beide Seiten hören zuerst die Ansage, danach wird bis zum Gesprächsende aufgezeichnet
- Aufnahmen im Anrufverlauf anhören, solange sie noch auf dem SBC liegen (auch vom zweiten SBC). Jedes Anhören wird im Log vermerkt
- Anrufverlauf: Filter nach Richtung, Ergebnis, Inland/Ausland, nur aufgezeichnete Gespräche und nur Gespräche mit Ton-Problem; der CSV-Export übernimmt die Filter
- Anrufverlauf: Symbol bei der externen Nummer zeigt Inland (Schweizerkreuz) oder Ausland (Globus)

### Behoben

- Anrufverlauf: Einträge werden sofort vollständig in die Datei geschrieben (bisher konnte ein Eintrag kurz fehlen, wenn der Verlauf direkt nach dem Gespräch abgefragt wurde)

## [0.12.1] – 2026-12-18

### Behoben

- Weboberfläche nutzt die ganze Fensterbreite (bisher höchstens 1400 Pixel), damit der Anrufverlauf mit Details ohne seitliches Scrollen Platz hat

## [0.12.0] – 2026-12-18

### Neu

- Anrufverlauf mit Details: Ein Klick auf ein Gespräch zeigt pro Seite (Provider und Teams) IP-Adresse, Gegenstelle (User-Agent), Gateway, SIP Call-ID, Codecs, Verschlüsselung, Paketzahlen, verlorene bzw. verspätete Pakete und die Sprachqualität (MOS), dazu Zeit bis zur Annahme und wer aufgelegt hat
- Anrufverlauf als CSV exportieren (für Excel: Semikolon, UTF-8)

## [0.11.0] – 2026-12-18

### Neu

- Einstellung «Stimme der Ansage»: männliche oder weibliche Stimme (beide mitgeliefert) oder eigene Datei. Jede Variante lässt sich in den Einstellungen anhören
- Eigene Ansage direkt in der Weboberfläche hochladen (WAV, MP3, M4A/AAC, OGG, FLAC bis 25 MB und 30 Sekunden). Die Datei wird in WAV umgewandelt, Stille gekürzt und die Lautstärke angeglichen; bei zwei SBCs wird sie auf den Sekundärknoten übertragen
- Zweite Wartemusik «Melodie 2 (E-Piano)», eigens erzeugt und CC0. Neue Einstellung «Musikstück» (Melodie 1, Melodie 2 oder eigene Datei) mit Hörprobe; eigene Wartemusik lässt sich wie die Ansage in der Weboberfläche hochladen (bis 2 Minuten)
- Gesperrte Vorwahlen nehmen jetzt auch nationale Bereiche mit 0 an (z. B. 0848, 0842) sowie internationale mit + oder 00. So lässt sich die Sperre der Mehrwertnummern um eigene Bereiche ergänzen

### Geändert

- Mitgelieferte Dateien heissen jetzt `aufzeichnung-maennlich.wav`, `aufzeichnung-weiblich.wav`, `wartemusik-arpeggio.wav` und `wartemusik-klavier.wav`. Eigene Dateien unter `sounds/` gelten weiterhin, solange in den Einstellungen nichts anderes gewählt ist

### Behoben

- Spalte «Ton»: «kein Ton vom Provider» statt «kein Ton von Provider»

## [0.10.0] – 2026-12-18

### Neu

- Ton-Prüfung bei laufenden Gesprächen: Die Weboberfläche fragt alle 4 Sekunden die RTP-Zähler beider Seiten ab. Unter «Gespräche» zeigt die neue Spalte «Ton», ob von Provider und Teams Ton ankommt (mit Paketzahlen und MOS als Tooltip). Kommt von einer Seite 8 Sekunden lang nichts, erscheint «kein Ton von …», im Log steht eine Warnung und der Anrufverlauf merkt sich das Problem

### Geändert

- Neue Ansage vor aufgezeichneten Gesprächen: «Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet.» mit natürlicherer Stimme

### Behoben

- Eingehende Anrufe: Schickt der Provider die nationale Nummer als Anzeigenamen (z. B. 0791234567), zeigte Teams diese statt der Nummer mit +41 an. Ein reiner Ziffern-Name wird jetzt durch die Nummer im Format +41… ersetzt
- Absender im Format +41… werden auch dann sauber übernommen, wenn der Provider sie schon international schickt

## [0.9.2] – 2026-12-18

### Behoben

- Einstellungen: Hinweis zur Ansage vor der Aufzeichnung nennt jetzt Art. 179ter StGB (Strafbarkeit) und die Ausnahmen nach Art. 179quinquies StGB richtig
- Einstellungen: Ja/Nein-Auswahl zeigt «Ein» und «Aus» statt «true» und «false»

## [0.9.1] – 2026-12-18

### Neu

- README: Abschnitt «Anforderungen an den Server» mit Richtwerten für CPU, RAM, Disk, Netz und Standort

### Behoben

- `deploy/ops.sh update` konnte nach der Sicherung ohne Meldung abbrechen. Die Abfrage der Images ist robuster, und bei einem Fehler nennt das Skript jetzt Zeile und Befehl

## [0.9.0] – 2026-12-18

### Neu

- Wartemusik: Hält die Gegenseite das Gespräch (z. B. Halten-Taste am Handy), hört der Teams-Benutzer Musik statt Stille. Abschaltbar mit `HOLD_MUSIC`, mitgelieferte lizenzfreie Melodie, eigene Datei über `sounds/wartemusik.wav`

## [0.8.0] – 2026-12-18

### Neu

- Gesprächsaufzeichnung für ausgewählte Teams-Nummern (`RECORDING_NUMBERS`) mit Ansage vor der Aufzeichnung (eingehend vor dem Klingeln, ausgehend nach dem Abheben), Aufnahme in Stereo ab Annahme
- Anbindung eines externen Aufzeichnungssystems: Upload jeder Aufnahme mit Metadaten per HTTPS (`RECORDING_UPLOAD_URL`, `RECORDING_UPLOAD_AUTH`), danach lokal gelöscht; ohne Upload höchstens `RECORDING_LOCAL_DAYS` Tage aufbewahrt
- Übersicht zeigt Admins den Stand der Aufzeichnung, der Verlauf markiert aufgezeichnete Gespräche
- Mitgelieferte Ansage (`conf/sounds/aufzeichnung.wav`), eigene Ansage über `sounds/aufzeichnung.wav`
- README: Abschnitt «Gesprächsaufzeichnung» mit Hinweisen zu Art. 179ter/179quinquies StGB und DSG

### Geändert

- FreeSWITCH-Image enthält `mod_sndfile` (WAV für Ansagen und Aufnahmen)

## [0.7.1] – 2026-12-18

### Geändert

- Lizenz: GNU Affero General Public License v3.0 (`AGPL-3.0-only`) statt MIT

## [0.7.0] – 2026-12-18

### Neu

- Hochverfügbarkeit mit zwei SBCs: Der Primärknoten zeigt den Status beider Knoten, überträgt Einstellungen auf den Sekundärknoten (ohne Zugangsdaten, `CLUSTER_NO_SYNC`), erkennt Abweichungen («Jetzt abgleichen») und startet beim sofortigen Übernehmen zuerst den Sekundärknoten, dann sich selbst neu. Gespräche und Verlauf beider Knoten in einer Liste
- Knoten-Schnittstelle mit AES-256-GCM, Zeitstempel und Schutz gegen Wiederholung; `scripts/firewall.sh` lässt sie nur vom anderen Knoten zu
- `scripts/teams-setup.ps1` nimmt mehrere SBCs (`-SbcFqdn sbc1…,sbc2…`) und trägt alle in die Voice Route ein
- Einstellungen in einklappbaren Gruppen mit «Alle aufklappen» / «Alle zuklappen»

### Geändert

- Meldung bei Anmeldung ohne MFA nennt die Lösung (Conditional-Access-Richtlinie für die App)

## [0.6.0] – 2026-12-18

### Sicherheit

- Schutz vor Missbrauch (Gebührenbetrug): Anrufe aus Teams nur in erlaubte Länder (`ALLOWED_COUNTRY_CODES`), immer gesperrte Vorwahlen für Satelliten- und Sonderdienste (`BLOCKED_PREFIXES`), Begrenzung gleichzeitiger Gespräche pro Absender und gesamt (`MAX_CALLS_PER_USER`, `MAX_OUTBOUND_CALLS`), Höchstdauer (`MAX_CALL_MINUTES`). Notrufe und Kurznummern sind ausgenommen. Alle Werte in der Weboberfläche einstellbar
- Warnung bei auffällig vielen Auslandsanrufen pro Stunde (`FRAUD_ALERT_PER_HOUR`) in der Übersicht und im Log
- Weiterleitungen aus Teams (REFER) nur noch an Ziele bei `*.pstnhub.microsoft.com`
- Abmelden sperrt das Sitzungs-Cookie serverseitig bis zu seinem Ablauf
- Log nur noch für Admins; Leser sehen Rufnummern in der Gesprächsliste gekürzt
- Warnung in der Übersicht, wenn die TLS-Prüfung zu Teams ausgeschaltet ist

### Neu

- Lizenzdatei (MIT)
- README: Abschnitt «Schutz vor Missbrauch» mit Empfehlungen für Teams, Entra ID und Provider

### Geändert

- `IMAGE_TAG`: Empfehlung, im Betrieb eine feste Version statt `latest` zu verwenden

## [0.5.0] – 2026-12-18

### Neu

- Anrufverlauf (Menü «Verlauf», nur Admins): Beginn, Richtung, Nummern, Dauer, Ergebnis und Codec jedes Gesprächs. Gespeichert werden nur Metadaten, keine Inhalte; Aufbewahrung mit `CDR_RETENTION_DAYS` (Standard und Höchstwert 30 Tage, 0 = aus), ältere Einträge werden automatisch gelöscht
- Einstellungen: ausführliche Erklärung zu jeder Einstellung hinter einem Info-Symbol
- `install.sh` erkennt eine aktive ufw-Firewall und zeigt die nötigen Freigaben an
- README: App-Registrierung ohne Skript, Lizenzen, Telefonzentrale mit Ressourcenkonto, Betrieb hinter Pangolin, Abschnitt «Getestet» und weitere Einträge in der Fehlersuche

### Geändert

- Übersicht zeigt aktive Gespräche statt «Gesprächsbeine» (ein Gespräch belegt zwei Sitzungen in FreeSWITCH); Einstellung heisst jetzt «Max. Sitzungen»
- Gespräche: Verschlüsselung wird je Seite angezeigt (z. B. «Provider nein · Teams ja»)

### Behoben

- Gespräche: Codec und Verschlüsselung blieben leer (FreeSWITCH liefert sie nur über `show detailed_calls`)

## [0.4.0] – 2026-12-18

### Neu

- `scripts/tls-from-traefik.sh` übernimmt das SIP/TLS-Zertifikat aus der `acme.json` eines Traefik-Reverse-Proxys (z. B. Pangolin), wenn Port 80 belegt ist und keine DNS-Challenge möglich ist. Mit `--install` als täglicher systemd-Timer, bei neuem Zertifikat wird FreeSWITCH ohne Gesprächsabbruch neu geladen

## [0.3.1] – 2026-12-18

### Behoben

- CI: `xmllint` wird installiert. Bisher brach der Lauf bei der XML-Prüfung ab, und es wurden keine Images nach ghcr.io veröffentlicht

## [0.3.0] – 2026-12-18

### Neu

- Anmeldung an der Weboberfläche ausschliesslich über Microsoft Entra ID (OpenID Connect mit PKCE, Nonce und State)
- MFA ist Pflicht und wird über den Claim `amr` im Zugriffstoken des eigenen API-Scopes `access` geprüft
- App-Rollen `SBC.Admin` (alles) und `SBC.Reader` (nur lesen)
- Änderungen nur mit Anmeldung, die höchstens 30 Minuten alt ist, sonst erneute Anmeldung
- Abmelden mit Abmeldung bei Entra ID
- Ablaufwarnung für das Zertifikat der App (ab 30 Tagen, ab 14 Tagen rot) und tägliche Warnung im Log
- Versionsseite mit diesem Changelog in der Weboberfläche
- Logo und neues dunkles Design mit Seitenleiste, Schrift Sora lokal eingebunden
- Skripte `gui-cert.sh` (Zertifikat erzeugen) und `entra-app.ps1` (App-Registrierung)
- `deploy/install.sh` (Erstinstallation) und `deploy/ops.sh` (status, update mit automatischem Rücksprung, rollback, backup, log)
- GitHub Action: Prüfungen (fmt, clippy, Tests, shellcheck, XML) und Images auf ghcr.io
- Screenshots im README

### Geändert

- Die Weboberfläche meldet sich bei Entra ID nur mit Zertifikat an (private_key_jwt); ein Client-Secret wird abgewiesen
- Sitzung als `__Host-`-Cookie, höchstens 8 Stunden, endet nach 60 Minuten Inaktivität
- Container gehärtet: `read_only`, `no-new-privileges`, Capabilities entzogen; Weboberfläche im distroless-Image als Benutzer 10001
- Zertifikat der Weboberfläche als Docker-Secret (`secrets/entra.pem`)
- Images werden von ghcr.io bezogen (`IMAGE_TAG`), lokales Bauen bleibt möglich

### Sicherheit

- Passwort-Anmeldung entfernt (`GUI_USER`, `GUI_PASSWORD_HASH` entfallen)

## [0.2.0] – 2026-12-18

### Neu

- Weboberfläche in Rust: Übersicht mit Gateways, Profilen und Zertifikat, aktive Gespräche mit Beenden, Live-Log, Einstellungen
- Einstellungen aus der Weboberfläche werden beim Neustart von FreeSWITCH übernommen (sofort oder sobald kein Gespräch läuft, abbrechbar)

### Geändert

- Provider-Seite neutral: Profil, Gateway und Variablen heissen `provider` bzw. `PROVIDER_*`
- Microsoft-Netze gemäss «Plan Direct Routing» aktualisiert (`52.112.0.0/14`, `52.120.0.0/14`)

## [0.1.0] – 2026-12-18

### Neu

- FreeSWITCH als SBC zwischen Microsoft Teams Direct Routing und einem SIP-Trunk mit Registrierung
- Docker-Image aus dem Quellcode, Konfiguration über `.env`
- TLS/SRTP Richtung Teams, FQDN im Contact-Header, Failover über alle drei Microsoft-Proxys
- Rufnummern-Normalisierung, Sperre für Mehrwertnummern, REFER-Weiterleitungen aus Teams
- Zertifikatswechsel ohne Gesprächsabbruch, nftables-Skript, Teams-Einrichtung per PowerShell
