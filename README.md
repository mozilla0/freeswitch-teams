# freeswitch-teams

**Deutsch** · [English](README.en.md)

FreeSWITCH als Session Border Controller (SBC) zwischen **Microsoft Teams Direct Routing** und einem **beliebigen SIP-Trunk mit Registrierung**. Läuft als Docker-Container auf einem Linux-Server oder einer VPS, mit einer Weboberfläche in Rust für Status, Gespräche, Log und Einstellungen. Anmeldung an der Weboberfläche nur über Microsoft Entra ID mit MFA.

```
Teams (sip/sip2/sip3.pstnhub.microsoft.com)
        │  SIP/TLS 5061 · SRTP
        ▼
┌─────────────────────────────────────────────┐
│ FreeSWITCH                                  │
│  Profil «teams»  ◄──►  Profil «provider»    │
│  (B2BUA, Nummernumschreibung, REFER)        │
│                                             │
│  Weboberfläche (Rust) ── Event Socket 8021  │
└─────────────────────────────────────────────┘
        │  SIP/UDP 5080 (oder TCP/TLS) · RTP, Registrierung
        ▼
SIP-Provider
```

## Screenshots

| | |
|---|---|
| ![Anmeldung](docs/screenshots/anmeldung.png) | ![Übersicht](docs/screenshots/uebersicht.png) |
| **Anmeldung** – nur Microsoft Entra ID mit MFA | **Übersicht** – FreeSWITCH, Zertifikate, Aktionen, Gateways, SIP-Profile |
| ![Gespräche](docs/screenshots/gespraeche.png) | ![Log](docs/screenshots/log.png) |
| **Gespräche** – aktive Gespräche mit Codec und Verschlüsselung je Seite, beenden | **Log** – FreeSWITCH-Log live mit Filter |
| ![Verlauf](docs/screenshots/verlauf.png) | ![Einstellungen](docs/screenshots/einstellungen.png) |
| **Verlauf** – Metadaten der Gespräche der letzten 30 Tage (nur Admins) | **Einstellungen** – Provider, Rufnummern, System, Erklärung hinter dem Info-Symbol |
| ![Version](docs/screenshots/version.png) | |
| **Version** – Build und Changelog | |

Gateways, Gespräche und Verlauf in den Screenshots sind Beispieldaten aus einer Testumgebung.

> **Hinweis:** FreeSWITCH ist kein von Microsoft zertifizierter SBC. Microsoft leistet für Direct Routing mit nicht zertifizierten SBCs keinen Support. Für produktive Kundenumgebungen ist ein zertifizierter SBC die sicherere Wahl.

## Funktionen

- SIP über TLS 1.2/1.3 und SRTP (SDES) Richtung Teams, RTP Richtung Provider
- FQDN im Contact-Header und in den OPTIONS-Pings (Pflicht für Direct Routing)
- Ausfallsicherheit über alle drei Microsoft-Proxys
- Registrierung beim Provider mit Benutzer und Passwort, SIP über UDP, TCP oder TLS
- Rufnummern-Normalisierung: eingehend nach E.164 (+41…), ausgehend im Format, das der Provider erwartet
- Weiterleitungen aus Teams (REFER) werden im SBC aufgelöst, auch an Teams-Benutzer (REFER ohne Benutzerteil)
- Sperre für Mehrwertnummern (0900/0901/0906)
- Zugriff nur von den Microsoft-Netzen bzw. den Netzen des Providers
- Zertifikat aus beliebigem ACME-Client (z. B. certbot), Wechsel ohne Gesprächsabbruch
- Konfiguration über eine `.env`, Provider-Einstellungen zusätzlich über die Weboberfläche
- Media Bypass ist bewusst ausgeschaltet (FreeSWITCH unterstützt die ICE-Lite-Rolle für Teams nicht sauber)

## Voraussetzungen

| Was | Details |
|---|---|
| Server | Linux mit Docker und Docker Compose, öffentliche IPv4-Adresse (ohne NAT am einfachsten) – siehe [Anforderungen an den Server](#anforderungen-an-den-server) |
| FQDN | z. B. `sbc.example.ch`, A-Record auf die öffentliche IP. Die Domain muss im M365-Tenant verifiziert sein. |
| Zertifikat | Öffentlich vertrauenswürdig (Let's Encrypt geht), FQDN im CN oder SAN |
| Teams | Lizenzen *Teams Phone* und *Microsoft Teams* für jeden Benutzer |
| SIP-Trunk | Trunk mit Registrierung (Benutzername und Passwort) |
| Firewall | siehe [Firewall](#firewall) |

### Anforderungen an den Server

Ein kleiner virtueller Server (Einstiegs-VPS) genügt. Der SBC leitet die Sprache nur weiter und verschlüsselt sie zu Teams (SRTP); solange beide Seiten denselben Codec sprechen (G.711, Standard), wird nichts umgerechnet. Die Werte sind Richtwerte:

| | Minimum | Empfohlen |
|---|---|---|
| CPU | 1 vCPU | 2 vCPU |
| RAM | 1 GB | 2 GB |
| Disk | 10 GB | 20 GB, mehr bei lokaler Zwischenablage von Aufnahmen |
| Gleichzeitige Gespräche | etwa 10 | etwa 25–50 (Standard `MAX_SESSIONS=50` = 25 Gespräche) |
| Netz | 100 kbit/s pro Gespräch und Richtung | symmetrische Anbindung, geringe Paketverluste |

Worauf es sonst ankommt:

- **Feste öffentliche IPv4-Adresse** direkt am Server (oder 1:1-NAT). Teams und der Provider müssen den SBC unter dieser Adresse erreichen; IPv6 ist nicht nötig
- **Standort Schweiz oder EU:** kurze Wege zu den europäischen Microsoft-Rechenzentren und zum Provider halten die Verzögerung gering (Ping zu `sip.pstnhub.microsoft.com` idealerweise unter 50 ms)
- **Firewall des Hosters** (falls vorhanden) frei einstellbar für TCP 5061, UDP/TCP 5080 und den RTP-Bereich
- **Linux** mit aktuellem Docker Engine und Compose-Plugin, z. B. Debian 12/13 oder Ubuntu 22.04/24.04 (x86_64)
- **Uhrzeit per NTP:** wichtig für TLS und bei zwei SBCs für die Knoten-Schnittstelle
- **Keine SIP-ALG** oder SIP-«Optimierung» im Netz vor dem Server
- Für Hochverfügbarkeit zwei Server an **verschiedenen Standorten**, idealerweise bei verschiedenen Anbietern

Der SBC verträgt sich mit anderen Diensten auf demselben Server (z. B. Reverse Proxy, weitere Container), solange die Ports nicht doppelt belegt sind. Bei vielen gleichzeitigen Gesprächen lohnt sich ein eigener Server.

## Schnellstart

```bash
git clone https://github.com/mozilla0/freeswitch-teams.git
cd freeswitch-teams
sudo GHCR_PAT=… deploy/install.sh
```

`install.sh` fragt die wichtigsten Werte ab, legt die `.env` an, erzeugt Passwörter und das Zertifikat für Entra ID (`secrets/entra.pem`), meldet sich bei ghcr.io an und startet die Container. Danach:

1. Zertifikat für SIP/TLS bereitstellen ([Zertifikat](#zertifikat))
2. App-Registrierung in Entra ID anlegen ([Weboberfläche › App-Registrierung](#app-registrierung))
3. Firewall einrichten ([Firewall](#firewall)) und die Weboberfläche über den Reverse Proxy veröffentlichen
4. Teams konfigurieren ([Teams einrichten](#teams-einrichten))

Selbst bauen statt Images von ghcr.io: `docker compose build` (FreeSWITCH wird aus dem Quellcode kompiliert, 10–20 Minuten).

## Konfiguration (.env)

| Variable | Standard | Beschreibung |
|---|---|---|
| `SBC_FQDN` | – | FQDN des SBC (Pflicht) |
| `PUBLIC_IP` | leer | Öffentliche IP für RTP. Leer = `SBC_FQDN` per DNS auflösen |
| `LOCAL_IP` | leer | Lokale Bind-Adresse. Leer = automatisch |
| `TEAMS_TLS_PORT` | `5061` | SIP/TLS-Port Richtung Teams |
| `RTP_START_PORT` / `RTP_END_PORT` | `40000` / `40999` | RTP-Portbereich |
| `MAX_SESSIONS` | `50` | Höchstzahl Sitzungen; ein Gespräch belegt zwei (Provider- und Teams-Seite), 50 = 25 gleichzeitige Gespräche |
| `DEFAULT_COUNTRY_CODE` | `41` | Für die Umwandlung von `0…` nach `+41…` |
| `BLOCK_PREMIUM` | `true` | 0900/0901/0906 sperren |
| `ALLOWED_COUNTRY_CODES` | `41,423,49,43,33,39` | Erlaubte Länder für Anrufe aus Teams (leer = alle) |
| `BLOCKED_PREFIXES` | `870,881,882,883,979,808` | Immer gesperrte Nummernbereiche, international (`881`, `+4190`) oder national (`0848`) |
| `MAX_CALLS_PER_USER` / `MAX_OUTBOUND_CALLS` | `2` / `10` | Gleichzeitige Gespräche nach aussen pro Absender / gesamt (0 = unbegrenzt) |
| `MAX_CALL_MINUTES` | `240` | Höchstdauer eines Gesprächs nach aussen (0 = unbegrenzt) |
| `FRAUD_ALERT_PER_HOUR` | `20` | Warnung ab so vielen Auslandsanrufen pro Stunde (0 = aus) |
| `ABUSE_ALERT_PER_HOUR` | `5` | Warnung ab so vielen vom Missbrauchsschutz abgewiesenen Anrufen pro Stunde (0 = aus) |
| `ALERT_MAIL_TO` / `ALERT_MAIL_FROM` | leer | Warnungen zusätzlich per E-Mail (Empfänger kommagetrennt, Absenderpostfach), siehe «Warnungen per E-Mail» |
| `RTP_AUTO_ADJUST` | `safe` | Schutz vor RTP-Übernahme: `safe` (nur Quelle aus dem SDP), `off` (nie umlernen), `on` (altes Verhalten, nur hinter NAT) |
| `HOLD_MUSIC` | `true` | Wartemusik für den Teams-Benutzer, wenn die Gegenseite das Gespräch hält |
| `HOLD_MUSIC_TRACK` | `arpeggio` | Musikstück: `arpeggio`, `klavier` oder `eigene` |
| `RECORDING_ANNOUNCEMENT_VOICE` | `maennlich` | Stimme der Ansage: `maennlich`, `weiblich` oder `eigene` |
| `TLS_VERIFY_POLICY` | `out` | Zertifikat von Microsoft prüfen (`none` nur zur Fehlersuche) |
| `LOG_LEVEL` | `info` | `debug`, `info`, `notice`, `warning`, `err` |
| `TLS_HOST_DIR` | `/etc/letsencrypt` | Verzeichnis, das in den Container gemountet wird |
| `TLS_FULLCHAIN` / `TLS_PRIVKEY` | – | Pfade zu Fullchain und privatem Schlüssel (Pflicht) |
| `PROVIDER_PROXY` | – | Server des Providers, optional mit Port (Pflicht) |
| `PROVIDER_USERNAME` / `PROVIDER_PASSWORD` | – | Zugangsdaten des Trunks (Pflicht) |
| `PROVIDER_REALM` | leer | Realm. Leer = Hostname aus `PROVIDER_PROXY` |
| `PROVIDER_TRANSPORT` | `udp` | `udp`, `tcp` oder `tls` |
| `PROVIDER_SIP_PORT` / `PROVIDER_TLS_PORT` | `5080` / `5081` | Lokale Ports Richtung Provider |
| `PROVIDER_NUMBER_FORMAT` | `plus` | Format Richtung Provider: `plus` (+41…), `digits` (41…), `00` (0041…), `national` (0…) |
| `PROVIDER_CALLER_ID_IN_FROM` | `true` | Absendernummer im From-Header |
| `PROVIDER_ALLOWED_CIDRS` | leer | Netze des Providers, kommagetrennt. Leer = alle (nicht empfohlen) |
| `PROVIDER_MEDIA_CIDRS` | leer | Mediaserver des Providers für die Host-Firewall. Gesetzt = RTP nur von Microsoft und dem Provider |
| `ESL_PASSWORD` | – | Passwort für den Event Socket (nur lokal, Pflicht) |
| `GUI_PUBLIC_URL` | – | Öffentliche Adresse der Weboberfläche (Pflicht, `https://`) |
| `GUI_BIND` | `127.0.0.1:8088` | Adresse, auf der die Weboberfläche lauscht |
| `ENTRA_TENANT_ID` / `ENTRA_CLIENT_ID` | – | Tenant- und Anwendungs-ID der App-Registrierung (Pflicht) |
| `ENTRA_CERT_FILE` | `/run/secrets/entra_cert` | Zertifikat + privater Schlüssel (Docker-Secret aus `secrets/entra.pem`) |
| `GUI_SESSION_SECRET` | leer | Schlüssel für Sitzungs-Cookies (min. 32 Zeichen). Leer = zufällig pro Start |
| `GUI_LOG_LEVEL` | `info` | Detailgrad in der Log-Ansicht |
| `IMAGE_TAG` | `latest` | Tag der Images auf ghcr.io. Im Betrieb eine feste Version setzen (z. B. `0.6.0`) |

Die Konfiguration unter `conf/` ist in den Container gemountet. Nach Änderungen reicht `docker compose restart freeswitch`.

### Netze des Providers

Die IP-Adressen der Provider-Server stehen meist in der Doku des Providers (Stichwort «Firewall-Regeln»). Trag die Netze in `PROVIDER_ALLOWED_CIDRS` ein, z. B. `198.51.100.0/27,203.0.113.8/31`. Zum Prüfen hilft nach dem ersten eingehenden Anruf ein SIP-Trace (`sofia global siptrace on`).

## Weboberfläche

Die Weboberfläche ist ein eigener Container (`gui`), geschrieben in Rust (axum). Sie spricht über den Event Socket mit FreeSWITCH.

| Bereich | Inhalt |
|---|---|
| Übersicht | Version, Laufzeit, aktive Gespräche, Zertifikate mit Restlaufzeit, Gateways (erreichbar, registriert, Ping, Anrufzähler), SIP-Profile, Aktionen |
| Gespräche | Aktive Gespräche mit Richtung, Nummern, Dauer, Codec und Verschlüsselung je Seite; Gespräch beenden |
| Verlauf | Metadaten beendeter Gespräche (nur Admins), Filter nach Zeitraum und Nummer |
| Log | FreeSWITCH-Log live, mit Filter, Anhalten und Mitlaufen (nur Admins) |
| Einstellungen | Provider-Zugang, Rufnummernformat, erlaubte Netze, Ländervorwahl, Mehrwertnummern-Sperre, Loglevel, TLS-Prüfung – jeweils mit Erklärung hinter dem Info-Symbol |
| Version | Build-Angaben und Changelog |

Die Weboberfläche gibt es in Deutsch, Englisch, Französisch und Italienisch; die Sprache lässt sich unten in der Seitenleiste und auf der Anmeldeseite wählen. Das Changelog ist auf Deutsch.

### Anrufverlauf

Die Weboberfläche speichert zu jedem beendeten Gespräch die Metadaten: Beginn, Ende, Dauer, Richtung, Nummern, Ergebnis (Hangup-Cause, SIP-Status), wer aufgelegt hat, Codec und SIP Call-ID, dazu pro Seite (Provider und Teams) IP-Adresse, Gegenstelle (User-Agent), Gateway, Codecs, Verschlüsselung, Paketzahlen, verlorene Pakete und Sprachqualität (MOS). Ein Klick auf ein Gespräch zeigt diese Details. Filtern lässt sich nach Nummer, Richtung, Ergebnis, Inland/Ausland (Symbol bei der externen Nummer), aufgezeichneten Gesprächen und Gesprächen mit Ton-Problem; «Als CSV exportieren» lädt die gefilterten Einträge herunter. Gesprächsinhalte werden im Verlauf nie gespeichert.

- Ablage: Docker-Volume `sbc-shared`, eine Datei pro Tag (`cdr/JJJJ-MM-TT.jsonl`, nur für den Container-Benutzer lesbar)
- Aufbewahrung: `CDR_RETENTION_DAYS` in der `.env`, Standard und Höchstwert **30 Tage**, `0` schaltet den Verlauf aus. Ältere Tagesdateien löscht die Weboberfläche automatisch
- Sichtbar nur für `SBC.Admin`, weil der Verlauf Rufnummern enthält (Personendaten). Gegebenenfalls Mitarbeitende über die Aufbewahrung informieren

### Anmeldung und Rollen

- Anmeldung **nur über Microsoft Entra ID** (OpenID Connect, Authorization Code mit PKCE, Nonce und State). Kein Passwort-Login.
- **MFA ist Pflicht** und lässt sich nicht abschalten. Geprüft wird der Claim `amr` im Zugriffstoken des eigenen API-Scopes `api://<client-id>/access` (akzeptiert: `mfa`, Windows Hello for Business, FIDO2/Passkey).
- Die App meldet sich bei Entra ID **nur mit Zertifikat** an (private_key_jwt, RFC 7523). Ein Client-Secret wird beim Start abgewiesen.
- **Rollen:** `SBC.Reader` sieht Status, laufende Gespräche (Rufnummern gekürzt) und Einstellungen. `SBC.Admin` sieht zusätzlich Log und Verlauf mit vollen Nummern und darf Einstellungen ändern, Aktionen ausführen und Gespräche beenden. Ohne Rolle keine Anmeldung.
- Änderungen nur mit einer Anmeldung, die höchstens **30 Minuten** alt ist; sonst fordert die Oberfläche eine erneute Anmeldung an.
- Sitzung als `__Host-`-Cookie (HttpOnly, Secure, SameSite=Lax, signiert), höchstens **8 Stunden**, endet nach **60 Minuten** Inaktivität.
- Abmelden löscht die Sitzung, sperrt das Cookie serverseitig bis zu seinem Ablauf (ein kopiertes Cookie gilt danach nicht mehr) und meldet auch bei Entra ID ab.
- Strenge Content-Security-Policy ohne Inline-Skripte und externe Quellen, Schrift lokal eingebunden.

### App-Registrierung

Auf dem Server das Zertifikat erzeugen (macht `install.sh` bereits):

```bash
sudo scripts/gui-cert.sh          # secrets/entra.pem (privat, bleibt auf dem Server) und secrets/cert.pem (öffentlich)
```

Dann die App-Registrierung anlegen – auf einem Rechner mit PowerShell 7 und `Microsoft.Graph`, mit einer Kopie von `secrets/cert.pem` (nur der öffentliche Teil):

```powershell
./scripts/entra-app.ps1 -PublicUrl https://sbc-admin.example.ch -CertPath ./cert.pem `
  -AdminUpn anna@example.ch -ReaderGroupId <Objekt-ID einer Gruppe>
```

Das Skript erledigt:

- Umleitungs-URIs `<GUI_PUBLIC_URL>/auth/callback` und `<GUI_PUBLIC_URL>/login` (Abmeldung)
- API-Scope `access` unter `api://<client-id>` mit Administratorzustimmung (dazu `openid`, `profile`)
- App-Rollen `SBC.Admin` und `SBC.Reader`, «Zuweisung erforderlich» aktiv, Zuweisung der angegebenen Benutzer und Gruppen
- Zertifikat als einzige Anmeldeinformation – **kein Client-Secret anlegen**
- App-Logo aus `assets/entra-app-logo.png`

Ohne Skript im Entra Admin Center (App-Registrierungen):

1. Neue Registrierung, nur dieser Tenant, Plattform «Web», Umleitungs-URIs `<GUI_PUBLIC_URL>/auth/callback` und `<GUI_PUBLIC_URL>/login`
2. *Zertifikate & Geheimnisse*: `secrets/cert.pem` hochladen, kein Geheimnis anlegen
3. *Eine API verfügbar machen*: Anwendungs-ID-URI `api://<client-id>` setzen und den Bereich `access` anlegen (Administratoren und Benutzer). Fehlt das, lehnt Entra die Anmeldung mit `invalid_resource` (AADSTS500011) ab
4. *API-Berechtigungen*: Meine APIs › diese App › `access`, dazu Microsoft Graph `openid` und `profile`, dann Administratorzustimmung erteilen
5. *App-Rollen*: `SBC.Admin` und `SBC.Reader` (Benutzer/Gruppen)
6. *Unternehmensanwendungen* › diese App: «Zuweisung erforderlich» einschalten, Benutzer oder Gruppen den Rollen zuweisen

Die ausgegebenen Werte `ENTRA_TENANT_ID` und `ENTRA_CLIENT_ID` in die `.env` übernehmen und `docker compose up -d gui` ausführen. Zusätzlich empfehlenswert: eine Conditional-Access-Richtlinie mit MFA für die App.

### Zertifikat erneuern

Das Zertifikat ist 2 Jahre gültig. Ab 30 Tagen vor Ablauf warnt die Übersicht (Admins), ab 14 Tagen rot; das Log warnt täglich. Ablaufdatum und Fingerabdruck zeigt auch `deploy/ops.sh status`.

1. Altes Zertifikat sichern: `cp secrets/entra.pem secrets/entra.pem.alt`
2. Neues erzeugen: `sudo FORCE=1 scripts/gui-cert.sh`
3. `secrets/cert.pem` in der App-Registrierung **zusätzlich** hochladen (altes bleibt vorerst)
4. Umstellen: `docker compose up -d gui`, Anmeldung testen
5. Altes Zertifikat in Entra ID löschen, `secrets/entra.pem.alt` löschen

### Von Client-Geheimnis auf Zertifikat

Die Weboberfläche unterstützt keine Client-Secrets. Steht in der `.env` noch ein Secret (`ENTRA_CLIENT_SECRET` o. ä.), startet die Weboberfläche nicht und `deploy/ops.sh update` bricht ab. Umstellen: Zertifikat erzeugen und hochladen (siehe oben), Secret-Zeile aus der `.env` entfernen, Secret in Entra ID löschen, `docker compose up -d gui`.

### Veröffentlichen

Die Weboberfläche nie direkt ins Internet stellen, sondern über einen Reverse Proxy mit HTTPS (Adresse = `GUI_PUBLIC_URL`). Der Proxy darf Server-Sent Events nicht puffern (Log-Ansicht; bei nginx `proxy_buffering off;`).

- Proxy direkt auf dem Host (Caddy, nginx): Ziel `http://127.0.0.1:8088`
- Proxy in Docker (z. B. Pangolin/Traefik): `GUI_BIND` auf die IP der Docker-Bridge setzen (z. B. `172.17.0.1:8088`) und im Proxy `http://host.docker.internal:8088` bzw. `http://172.17.0.1:8088` als Ziel verwenden. `127.0.0.1` funktioniert hier nicht, weil der Proxy im eigenen Container läuft. Die Firewall muss Port 8088 von aussen sperren. Ist `ufw` aktiv, den Zugriff aus den Docker-Netzen erlauben: `ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8088 proto tcp`.
- Pangolin: Der Schalter «TLS aktivieren» der Ressource schaltet HTTPS für die Besucher ein und muss **an** sein; das Ziel selbst bleibt `http`. Ist er aus, gibt es für `https://` keine Route (Traefik antwortet «404 page not found»). Die Authentifizierung von Pangolin ausschalten – die Weboberfläche meldet selbst über Entra ID an.

Zum Testen ohne Proxy: `GUI_PUBLIC_URL=http://localhost:8088`, SSH-Tunnel `ssh -L 8088:127.0.0.1:8088 server`, Umleitungs-URI `http://localhost:8088/auth/callback` in der App-Registrierung ergänzen.

## Zertifikat

FreeSWITCH braucht den FQDN als öffentlich vertrauenswürdiges Zertifikat. Woher es kommt, spielt keine Rolle: Beim Start werden `TLS_FULLCHAIN` und `TLS_PRIVKEY` gelesen und in das Format umgewandelt, das FreeSWITCH erwartet (`agent.pem`, `cafile.pem` mit Zwischenzertifikaten und den System-CAs für die Prüfung von Microsoft).

### Beispiel mit certbot und DNS-Challenge

Läuft auf Port 80 schon ein Reverse Proxy, ist die DNS-Challenge am einfachsten. Für die meisten DNS-Anbieter gibt es ein certbot-Plugin (`certbot-dns-<anbieter>`), das über die API des Anbieters den TXT-Eintrag setzt:

```bash
sudo apt install certbot python3-pip
sudo pip install --break-system-packages certbot-dns-<anbieter>
# Zugangsdaten gemäss Doku des Plugins in /etc/letsencrypt/<anbieter>.ini, chmod 600

sudo certbot certonly --authenticator dns-<anbieter> \
  --dns-<anbieter>-credentials /etc/letsencrypt/<anbieter>.ini \
  -d sbc.example.ch
```

Ist Port 80 frei, geht auch `certbot certonly --standalone -d sbc.example.ch`.

### Zertifikat aus Traefik übernehmen (z. B. Pangolin)

Belegt ein Traefik-Reverse-Proxy Port 80 und bietet der DNS-Anbieter keine API, holt Traefik das Zertifikat. Das Skript übernimmt es daraus:

1. Im Reverse Proxy eine HTTPS-Ressource für `SBC_FQDN` anlegen, z. B. mit Ziel `http://172.17.0.1:8088`. Die Ressource darf jeden Zugriff sperren (Regel «Zugriff blockieren» für den Pfad `/*`), Traefik holt und erneuert das Zertifikat trotzdem.
2. Nach ein bis zwei Minuten übernehmen und täglichen Timer einrichten:

```bash
sudo apt install -y jq
sudo scripts/tls-from-traefik.sh --install
```

Das Skript sucht die `acme.json` an den üblichen Orten (sonst `ACME_JSON=<Pfad>` setzen), legt Zertifikat und Schlüssel unter `/etc/freeswitch-teams/tls` ab, passt `TLS_HOST_DIR`, `TLS_FULLCHAIN` und `TLS_PRIVKEY` in der `.env` an und lädt FreeSWITCH bei einem neuen Zertifikat neu. Der certbot-Hook unten wird dann nicht gebraucht.

### Automatische Erneuerung

```bash
sudo install -m 0755 scripts/certbot-deploy-hook.sh \
  /etc/letsencrypt/renewal-hooks/deploy/freeswitch-teams.sh
```

Der Hook ruft im Container `reload-tls.sh` auf. Das Skript bereitet das neue Zertifikat auf, wartet, bis keine Gespräche mehr laufen (höchstens 2 Stunden), und startet dann die SIP-Profile neu. Manuell geht das mit:

```bash
docker exec freeswitch-teams reload-tls.sh
```

## Firewall

| Richtung | Protokoll / Port | Quelle |
|---|---|---|
| Teams → SBC | TCP `TEAMS_TLS_PORT` (5061) | `52.112.0.0/14`, `52.120.0.0/14` |
| Teams ↔ SBC (Medien) | UDP `RTP_START_PORT`–`RTP_END_PORT` | `52.112.0.0/14`, `52.120.0.0/14` (Microsoft-Seite: Ports 3478–3481, 49152–53247) |
| Provider → SBC | UDP/TCP `PROVIDER_SIP_PORT`, TCP `PROVIDER_TLS_PORT` | `PROVIDER_ALLOWED_CIDRS` |
| Provider ↔ SBC (Medien) | UDP `RTP_START_PORT`–`RTP_END_PORT` | Mediaserver des Providers |
| Weboberfläche | TCP 8088 | nur lokal / Reverse Proxy |

Die Microsoft-Netze stammen aus [Plan Direct Routing](https://learn.microsoft.com/microsoftteams/direct-routing-plan). Microsoft empfiehlt, alle Teams-Netze freizugeben, nicht nur die per DNS aufgelösten Adressen.

`scripts/firewall.sh` legt eine eigene nftables-Tabelle an und lässt die übrigen Regeln des Hosts in Ruhe:

```bash
scripts/firewall.sh --print     # Regeln anzeigen
sudo scripts/firewall.sh        # anwenden
sudo scripts/firewall.sh --remove
```

- TCP `TEAMS_TLS_PORT` nur von den Microsoft-Netzen
- Provider-Ports nur aus `PROVIDER_ALLOWED_CIDRS` (falls gesetzt; ein Wert aus der Weboberfläche hat Vorrang vor der .env)
- RTP-Bereich nur von den Microsoft-Netzen, `PROVIDER_ALLOWED_CIDRS` und `PROVIDER_MEDIA_CIDRS`, sobald `PROVIDER_MEDIA_CIDRS` gesetzt ist; sonst offen (FreeSWITCH nimmt RTP nur für aktive Gespräche an)
- Event Socket (8021) nie von aussen

Ist auf dem Host zusätzlich `ufw` aktiv, blockt es die SBC-Ports unabhängig von dieser Tabelle. Dann dieselben Freigaben auch dort eintragen (`install.sh` weist darauf hin):

```bash
ufw allow from 52.112.0.0/14 to any port 5061 proto tcp
ufw allow from 52.120.0.0/14 to any port 5061 proto tcp
ufw allow from <Provider-Netz> to any port 5080      # je Netz aus PROVIDER_ALLOWED_CIDRS
ufw allow 40000:40999/udp
```

Die Mediaserver des Providers stehen meist in derselben Liste wie die SIP-Server. Fehlt eine Adresse, hört der Teams-Benutzer den Anrufer nicht; ein SIP-Trace oder `tcpdump -ni any udp portrange 40000-40999` zeigt die tatsächlichen Quellen. Ist die Tabelle einmal geladen, lädt `deploy/ops.sh update` sie nach jedem Update neu (als root).

Hat der Anbieter eine eigene Cloud-Firewall (z. B. im Kundenportal der VPS), müssen dort dieselben Ports offen sein. Port 5060 bleibt geschlossen, so laufen die meisten SIP-Scanner ins Leere. Auf Routern davor SIP-ALG ausschalten.

## Wartemusik

Drückt die Gegenseite «Halten» (z. B. am Handy), hört der Teams-Benutzer Musik statt Stille (`HOLD_MUSIC=true`, in der Weboberfläche unter *Ansagen und Musik*). Unter «Musikstück» (`HOLD_MUSIC_TRACK`) stehen zur Wahl:

- **Melodie 1 (Arpeggio)** und **Melodie 2 (E-Piano)**: eigens für dieses Projekt erzeugt und als CC0 freigegeben (`conf/sounds/wartemusik-*.wav`)
- **Eigene Datei**: in der Weboberfläche hochladen (WAV, MP3, M4A/AAC, OGG oder FLAC, höchstens 25 MB und 2 Minuten). Sie wird umgewandelt und etwas leiser gestellt; bei zwei SBCs wird sie auf den Sekundärknoten übertragen. Bei fremder Musik die Rechte für Wartemusik beachten.

Jede Variante lässt sich in den Einstellungen anhören. Hält der Teams-Benutzer selbst, spielt Teams seine eigene Wartemusik ab.

## Gesprächsaufzeichnung

Der SBC kann Gespräche ausgewählter Teams-Nummern aufzeichnen und an ein externes Aufzeichnungssystem übergeben. Er selbst speichert die Aufnahmen nur so lange, bis der Upload geklappt hat.

> **Rechtlicher Hinweis (Schweiz, keine Rechtsberatung):** Wer als Gesprächsteilnehmer ein nichtöffentliches Gespräch ohne Einwilligung der anderen aufnimmt, macht sich nach **Art. 179ter StGB** strafbar. Ausgenommen sind nach **Art. 179quinquies StGB** nur Gespräche mit Hilfs-, Rettungs- und Sicherheitsdiensten sowie Gespräche im Geschäftsverkehr über **Bestellungen, Aufträge, Reservationen und ähnliche Geschäftsvorfälle** – und diese Aufnahmen dürfen nur zum Beweis verwendet werden. Aufnahmen sind zudem **Personendaten nach DSG**: Zweck festlegen und transparent informieren (Art. 6 und 19 DSG), nur so lange aufbewahren wie nötig, Zugriff beschränken und Daten sicher übertragen (Art. 8 DSG). Mitarbeitende sind vorgängig zu informieren; eine dauernde Überwachung des Verhaltens am Arbeitsplatz ist unzulässig (Art. 26 ArGV 3). Die Ansage vor der Aufzeichnung deshalb eingeschaltet lassen und den Einsatz rechtlich prüfen lassen.

**Ablauf**

1. In der Weboberfläche unter *Einstellungen › Gesprächsaufzeichnung* die Teams-Nummern eintragen (z. B. die Nummer einer Bestellannahme), danach «Übernehmen»
2. Eingehend: Die Anrufenden hören vor dem Klingeln die Ansage (Early Media). Ausgehend: Die angerufene Person hört sie nach dem Abheben
3. Aufgezeichnet wird ab der Annahme, in Stereo (links die A-Seite, rechts die Gegenseite), als WAV
4. Die Weboberfläche lädt jede fertige Aufnahme hoch und löscht sie danach lokal. Klappt der Upload nicht, versucht sie es alle 30 Sekunden erneut; nach `RECORDING_LOCAL_DAYS` (Standard 7) wird die Aufnahme auch ohne Upload gelöscht

**Schnittstelle zum Aufzeichnungssystem**

`POST` an `RECORDING_UPLOAD_URL` (nur HTTPS), `Content-Type: multipart/form-data`, optional mit `Authorization: <RECORDING_UPLOAD_AUTH>`:

| Teil | Inhalt |
|---|---|
| `metadata` | JSON: `file`, `uuid`, `node`, `size`, `sha256` und `call` (Beginn, Annahme, Ende, Dauer, Richtung, Von, Nach, Ergebnis, Codec, SIP Call-ID aus dem Anrufverlauf) |
| `audio` | Die Aufnahme (`audio/wav`) |

Jede Antwort mit Status 2xx gilt als angenommen. Die meisten Aufzeichnungs- oder Ablagesysteme nehmen so etwas über einen kleinen Webhook entgegen (z. B. Azure Function, Power Automate mit HTTP-Trigger oder ein eigener Dienst, der die Datei in SharePoint oder einem Archiv ablegt).

**Ansage:** «Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet.» Unter Einstellungen › Gesprächsaufzeichnung › «Stimme der Ansage» stehen zur Wahl:

- **Männliche Stimme** (Standard) bzw. **Weibliche Stimme**: mitgeliefert unter `conf/sounds/`, synthetische Stimmen aus [Piper](https://github.com/rhasspy/piper) mit CC0-Stimmdaten
- **Eigene Datei**: direkt in der Weboberfläche hochladen (WAV, MP3, M4A/AAC, OGG oder FLAC, höchstens 10 MB und 30 Sekunden). Die Datei wird automatisch in WAV (Mono, 16 kHz) umgewandelt, Stille am Anfang und Ende gekürzt und die Lautstärke angeglichen. Bei zwei SBCs überträgt der Primärknoten sie auf den Sekundärknoten.

Jede Variante lässt sich in den Einstellungen anhören. Die Wahl gilt nach «Übernehmen».

**Aufzeichnung per Tastenkombination:** Unter «Aufzeichnung per Tastenkombination» eine Ziffer wählen (z. B. 8). Dann können Teams-Benutzer während eines Gesprächs im Wählfeld von Teams `*8` drücken: Beide Seiten hören die Ansage, danach wird bis zum Gesprächsende aufgezeichnet. Das gilt für alle Gespräche über den SBC, nicht nur für die «Aufzuzeichnenden Nummern». Ein zweites `*8` ändert nichts. Für ein späteres Stoppen gibt es keine Taste.

**Wer darf per Taste aufzeichnen?** Unter «Tastenkombination erlaubt für» die Objekt-ID einer Entra-Gruppe eintragen (z. B. «SBC Aufzeichnung»). Die Weboberfläche liest alle 10 Minuten über Microsoft Graph die Mitglieder und ihre Teams-Nummern; nur bei Gesprächen dieser Nummern reagiert der SBC auf die Taste. Ohne Gruppe dürfen alle. Benötigte Anwendungsberechtigungen der App-Registrierung (mit Administratorzustimmung, Anmeldung weiterhin per Zertifikat): `GroupMember.Read.All`, `TeamsTelephoneNumber.Read.All`.

**Ablage in SharePoint:** Statt an einen Webhook kann der SBC die Aufnahmen direkt in eine SharePoint-Bibliothek legen:

1. `scripts/sharepoint-setup.ps1` ausführen (PowerShell 7, PnP.PowerShell). Es legt die Site (Standard `/sites/app-callrecording`) und die Bibliothek «Aufzeichnungen» mit Spalten an, beschränkt die Bibliothek auf die Site-Besitzer und gibt der App des SBC Vollzugriff auf genau diese Site (`Sites.Selected`).
2. In der App-Registrierung die Anwendungsberechtigungen `Sites.Selected`, `TeamsTelephoneNumber.Read.All` und `User.Read.All` hinzufügen und zustimmen.
3. In der Weboberfläche «Ablage in SharePoint» auf die Site-Adresse setzen.

Fehlt der PnP-App die Graph-Berechtigung `Sites.FullControl.All`, bricht Schritt 1 bei der App-Berechtigung mit «Access denied» ab. Dann den Zugriff mit Microsoft Graph PowerShell erteilen und das Script mit `-SkipAppPermission` erneut starten:

```powershell
Connect-MgGraph -Scopes Sites.FullControl.All
$site = Invoke-MgGraphRequest GET "v1.0/sites/firma.sharepoint.com:/sites/app-callrecording"
$perm = Invoke-MgGraphRequest POST "v1.0/sites/$($site.id)/permissions" -Body (@{
  roles = @('write'); grantedToIdentities = @(@{ application = @{ id = '<CLIENT-ID-DES-SBC>'; displayName = 'Teams SBC' } }) } | ConvertTo-Json -Depth 5)
Invoke-MgGraphRequest PATCH "v1.0/sites/$($site.id)/permissions/$($perm.id)" -Body (@{ roles = @('fullcontrol') } | ConvertTo-Json)
```

Jede Aufnahme landet unter `Aufzeichnungen/JJJJ/MM/` mit Beginn, Richtung, Nummern, Dauer und Teams-Benutzer. Der beteiligte Teams-Benutzer erhält Leserecht auf seine Aufnahmen (ohne Einladungsmail); Site-Besitzer sehen alle. Die Löschfrist lässt sich mit einer Aufbewahrungsrichtlinie auf der Site steuern. In Teams zeigt sie die App [spfx-callrecording](https://github.com/mozilla0/spfx-callrecording) an.

**Anhören:** Im Anrufverlauf zeigen die Details eines aufgezeichneten Gesprächs einen Player, solange die Aufnahme noch auf dem SBC liegt (also bis zum Upload bzw. höchstens `RECORDING_LOCAL_DAYS`). Nur `SBC.Admin` kann Aufnahmen anhören; jeder Zugriff steht mit Benutzer und Gesprächs-UUID im Log.

Die Übersicht zeigt Admins den Stand (Upload-Ziel, noch nicht übertragene Aufnahmen, letzter Fehler); im Verlauf sind aufgezeichnete Gespräche markiert. Teams-interne Gespräche und Gespräche anderer Nummern erfasst der SBC nicht. Für eine umfassende Aufzeichnung in Teams sind zertifizierte Compliance-Recording-Lösungen gedacht.

## Hochverfügbarkeit mit zwei SBCs

Zwei SBCs an verschiedenen Standorten (z. B. zwei VPS bei verschiedenen Anbietern) halten die Telefonie auch beim Ausfall eines Servers am Laufen. Teams verteilt die Anrufe selbst auf beide und weicht aus, wenn einer nicht antwortet.

```
                 ┌──────────── Microsoft Teams ────────────┐
                 │   Voice Route: sbc1 + sbc2 (Ausweichen)  │
                 └───────┬──────────────────────────┬───────┘
                   TLS   │                          │   TLS
                 ┌───────┴──────┐  Knoten-API  ┌────┴─────────┐
                 │ sbc1 (Primär)│◄────────────►│ sbc2 (Sekund.)│
                 │ Weboberfläche│  AES-256-GCM │              │
                 └───────┬──────┘              └────┬─────────┘
                         └──── SIP-Provider ────────┘
```

**Was der Primärknoten übernimmt**

- Übersicht «Knoten»: Erreichbarkeit, Version, Gespräche, Teams-Gateways und Provider-Registrierung beider SBCs
- Einstellungen werden beim Speichern auf den Sekundärknoten übertragen. Weichen sie ab (z. B. weil er nicht erreichbar war), zeigt die Übersicht einen Hinweis mit «Jetzt abgleichen». Auf dem Sekundärknoten sind die Einstellungen schreibgeschützt
- «Übernehmen»: bei «sobald kein Gespräch läuft» warten beide; bei «sofort» startet zuerst der Sekundärknoten neu, danach – sobald er wieder bereit ist – der Primärknoten. So nimmt immer ein Knoten Anrufe an
- Gespräche und Verlauf beider Knoten in einer Liste (Spalte «Knoten»), Gespräche lassen sich auf beiden beenden

Fällt der Primärknoten aus, vermittelt der Sekundärknoten weiter; seine eigene Weboberfläche zeigt dann seinen Status (Einstellungen erst wieder über den Primärknoten).

**Knoten-Schnittstelle**

- Eigener Port (`CLUSTER_BIND`, z. B. `8089`), nur vom anderen Knoten erreichbar: `scripts/firewall.sh` sperrt alles ausser `CLUSTER_PEER_IP`; die Cloud-Firewall des Hosters entsprechend einstellen
- Jede Nachricht ist mit AES-256-GCM verschlüsselt und authentisiert (Schlüssel aus `CLUSTER_KEY`), mit Zeitstempel (±60 s) und Einmalwert gegen Wiederholung. Das Provider-Passwort ist damit auch ohne VPN geschützt; ein privates Netz (z. B. WireGuard) ist trotzdem empfohlen
- Die Uhren beider Server müssen per NTP synchron laufen

**Einrichten**

1. Zweiter Server mit eigenem FQDN (z. B. `sbc2.example.ch`), eigenem SIP/TLS-Zertifikat und eigener Installation (`deploy/install.sh`)
2. Primärknoten (`.env`): `CLUSTER_ROLE=primary`, `CLUSTER_NAME=sbc1`, `CLUSTER_PEER_URL=http://<IP sbc2>:8089`, `CLUSTER_PEER_IP=<IP sbc2>`. `install.sh` erzeugt `CLUSTER_KEY`
3. Sekundärknoten (`.env`): `CLUSTER_ROLE=secondary`, `CLUSTER_NAME=sbc2`, `CLUSTER_BIND=<IP sbc2>:8089`, `CLUSTER_PEER_IP=<IP sbc1>`, `CLUSTER_KEY` vom Primärknoten (direkt auf dem Server eintragen, nicht per Chat oder E-Mail)
4. Auf beiden: `sudo scripts/firewall.sh` und `docker compose up -d`
5. Entra ID: den Sekundärknoten mit eigener Adresse in derselben App-Registrierung eintragen (zusätzliche Umleitungs-URIs, sein Zertifikat `secrets/cert.pem` zusätzlich hochladen)
6. Teams: beide SBCs in die Voice Route aufnehmen:

```powershell
./scripts/teams-setup.ps1 -SbcFqdn sbc1.example.ch,sbc2.example.ch
```

**Provider:** Jeder Knoten registriert sich selbst. Entweder erlaubt der Provider mehrere Registrierungen auf demselben Konto, oder der zweite Knoten erhält ein eigenes SIP-Konto mit denselben Nummern als Ausweichziel. Zugangsdaten werden deshalb standardmässig nicht übertragen (`CLUSTER_NO_SYNC`) und auf dem Sekundärknoten in dessen `.env` gesetzt.

Begrenzungen (gleichzeitige Gespräche) und Anrufverlauf gelten pro Knoten.

## Schutz vor Missbrauch

Der teuerste Fall ist ein gekapertes Teams-Konto, das ins Ausland telefoniert. Der SBC begrenzt den Schaden in mehreren Stufen (Werte in der Weboberfläche unter *Einstellungen › Schutz vor Missbrauch*):

| Schutz | Wirkung |
|---|---|
| Netz | Teams nur über TLS aus den Microsoft-Netzen, Provider nur aus `PROVIDER_ALLOWED_CIDRS`, Port 5060 geschlossen, Event Socket nur lokal |
| Kein Relais | Anrufe vom Provider gehen nur zu Teams; Weiterleitungen (REFER) nur an `*.pstnhub.microsoft.com`; keine Registrierungen am SBC |
| Länder | Nur Ziele in `ALLOWED_COUNTRY_CODES`, alles andere wird mit 403 abgelehnt |
| Vorwahlen | `BLOCKED_PREFIXES` (Satellit, Sonderdienste, eigene Bereiche wie `0848`) und Mehrwertnummern immer gesperrt |
| Gleichzeitige Gespräche | Pro Absender `MAX_CALLS_PER_USER`, insgesamt `MAX_OUTBOUND_CALLS` – weitere Anrufe erhalten «besetzt» |
| Dauer | Gespräche nach aussen enden nach `MAX_CALL_MINUTES` |
| Warnung | Mehr als `FRAUD_ALERT_PER_HOUR` Auslandsanrufe oder mehr als `ABUSE_ALERT_PER_HOUR` abgewiesene Anrufe pro Stunde: roter Hinweis in der Übersicht, Eintrag im Log, auf Wunsch E-Mail |
| Medien | `RTP_AUTO_ADJUST=safe` (Provider-Seite; Teams ist mit ICE und SRTP geschützt): Sprachpakete nur von der Adresse aus dem SDP, fremde Quellen werden verworfen (RTP Bleed/Inject, CVE-2026-119293) |

Notrufe und Kurznummern (112, 117, 118, 144 …) sind von Begrenzungen und Höchstdauer ausgenommen.

Abgewiesene Anrufe erscheinen im Verlauf mit dem Grund («Gesperrt: Land», «Gesperrt: Grenze Benutzer», «Unbekanntes Ziel» …) und lassen sich mit dem Filter «Gesperrt» auflisten.

### Warnungen per E-Mail

1. Der App in Exchange Online erlauben, nur aus dem Absenderpostfach zu senden (RBAC für Anwendungen):

   ```powershell
   Connect-ExchangeOnline
   New-ServicePrincipal -AppId <client-id> -ObjectId <objekt-id-der-unternehmensanwendung> -DisplayName "SBC"
   New-DistributionGroup -Name "SBC Absender" -Type Security -Members sbc@firma.ch   # oder bestehende Gruppe
   New-ManagementScope -Name "SBC Absender" -RecipientRestrictionFilter "MemberOfGroup -eq '<DN der Gruppe>'"
   New-ManagementRoleAssignment -App <client-id> -Role "Application Mail.Send" -CustomResourceScope "SBC Absender"
   ```

   Die Graph-Berechtigung `Mail.Send` in der App-Registrierung braucht es dafür nicht; sie würde für alle Postfächer des Tenants gelten und gehört nicht dazu.
2. In der Weboberfläche unter *Schutz vor Missbrauch* «Absender der Warnungen» (z. B. ein freigegebenes Postfach `sbc@firma.ch`) und «Warnungen per E-Mail an» eintragen.

Mit «Test-Mail senden» unter «Absender der Warnungen» lässt sich der Versand sofort prüfen. Eine E-Mail geht beim Eintreten einer Warnung raus, danach höchstens eine pro Stunde, solange sie anhält.

### Sicherheitslücken schnell schliessen

Angriffe auf bekannte Lücken in Telefonanlagen kommen heute innert Stunden nach der Veröffentlichung. Darum:

- Die GitHub Action baut die Images jeden Montag ohne Cache neu (Sicherheitsupdates von Debian) und prüft täglich, ob eine neue FreeSWITCH-Version erschienen ist; dann legt sie ein Issue an.
- `deploy/ops.sh audit` vergleicht die laufende FreeSWITCH-Version und die Images mit den neuesten, prüft Provider-Netze, RTP-Schutz, Länderfreigabe, Firewall, SSH und Event Socket. Es zeigt keine Werte aus der .env, nur ob etwas fehlt. `deploy/ops.sh status` zeigt die Warnungen daraus.
- Kritische Updates innert 24 Stunden mit `deploy/ops.sh update` einspielen.

Ergänzend empfohlen:

- **Teams:** zwei Voice Routes, eine für die Schweiz (`^\+41`) in der PSTN-Usage aller Benutzer, eine fürs Ausland nur für Benutzer, die sie brauchen
- **Entra ID:** MFA per Conditional Access für alle Konten mit Teams Phone
- **Provider:** Kostenlimit und Sperre teurer Ziele im Kundenportal, falls angeboten

## Teams einrichten

Mit PowerShell 7 und dem Modul `MicrosoftTeams`:

```powershell
Install-Module MicrosoftTeams -Scope CurrentUser

# Gateway, PSTN-Usage, Voice Route und Voice Routing Policy anlegen
./scripts/teams-setup.ps1 -SbcFqdn sbc.example.ch

# zusätzlich Wählplan Schweiz und einen Benutzer aktivieren
./scripts/teams-setup.ps1 -SbcFqdn sbc.example.ch -CreateDialPlan `
  -UserUpn anna@example.ch -PhoneNumber +41441234567
```

Das Skript lässt sich mehrfach ausführen und aktualisiert vorhandene Objekte. Ob der SBC verbunden ist, siehst du nach einigen Minuten im Teams Admin Center unter *Sprache › Direct Routing* (SIP-Optionen-Status «Aktiv») oder in der Weboberfläche bei den Gateways `msteams1`–`msteams3`.

### Lizenzen

| Konto | Lizenz |
|---|---|
| Benutzer mit oder ohne eigene Nummer, die Anrufe von aussen annehmen oder tätigen | Microsoft 365 (z. B. Business Basic) + **Teams Phone Standard** |
| Ressourcenkonto einer Telefonzentrale oder Warteschlange | **Teams Phone Resource Account** (kostenlos) |

Ein Calling Plan ist nicht nötig, die Verbindung ins Festnetz läuft über den SBC. Direct Routing kennt keine Registrierung bei Microsoft: In der Weboberfläche steht bei `msteams1`–`msteams3` deshalb «ohne Registrierung», entscheidend ist «erreichbar».

### Benutzer ohne eigene Nummer

Wer nur Anrufe aus einer Zentrale oder Warteschlange annimmt, braucht trotzdem Teams Phone Standard und Enterprise Voice:

```powershell
Set-CsPhoneNumberAssignment -Identity kollege@example.ch -EnterpriseVoiceEnabled $true
```

### Telefonzentrale mit eigener Nummer

```powershell
$aaAppId = "ce933385-9390-45d1-9512-c8d228074e07"   # App-ID «Automatische Telefonzentrale»
$ra = New-CsOnlineApplicationInstance -UserPrincipalName zentrale@example.ch -ApplicationId $aaAppId -DisplayName "Zentrale"
Sync-CsOnlineApplicationInstance -ObjectId $ra.ObjectId -ApplicationId $aaAppId

# einige Minuten warten, bis das Konto in Entra ID sichtbar ist, dann Lizenz zuweisen
Connect-MgGraph -Scopes "User.ReadWrite.All","Organization.Read.All"
Update-MgUser -UserId zentrale@example.ch -UsageLocation CH
$sku = Get-MgSubscribedSku | Where-Object SkuPartNumber -eq "PHONESYSTEM_VIRTUALUSER"
Set-MgUserLicense -UserId zentrale@example.ch -AddLicenses @(@{SkuId = $sku.SkuId}) -RemoveLicenses @()

# nach 5–10 Minuten Nummer und Policy
Set-CsPhoneNumberAssignment -Identity zentrale@example.ch -PhoneNumber +41441234560 -PhoneNumberType DirectRouting
Grant-CsOnlineVoiceRoutingPolicy -Identity zentrale@example.ch -PolicyName sip-trunk

# Telefonzentrale, die alle Anrufe an einen Benutzer weiterleitet
$ziel   = New-CsAutoAttendantCallableEntity -Identity (Get-CsOnlineUser anna@example.ch).Identity -Type User
$option = New-CsAutoAttendantMenuOption -Action TransferCallToTarget -DtmfResponse Automatic -CallTarget $ziel
$flow   = New-CsAutoAttendantCallFlow -Name "Standard" -Menu (New-CsAutoAttendantMenu -Name "Standard" -MenuOptions @($option))
$aa     = New-CsAutoAttendant -Name "Zentrale" -LanguageId "de-DE" -TimeZoneId "W. Europe Standard Time" -DefaultCallFlow $flow
New-CsOnlineApplicationInstanceAssociation -Identities @($ra.ObjectId) -ConfigurationId $aa.Identity -ConfigurationType AutoAttendant
```

Begrüssung, Öffnungszeiten und Menü lassen sich danach im Teams Admin Center unter *Sprache › Automatische Telefonzentralen* anpassen. Für eine Warteschlange mit Vermittlungskonsole in Teams siehe [spfx-teams-attendant](https://github.com/mozilla0/spfx-teams-attendant).

## Betrieb

```bash
deploy/ops.sh status      # Container, Health, Gateways, Zertifikate, Warnungen der Sicherheitsprüfung
deploy/ops.sh audit       # Sicherheitsprüfung (Versionen, Netze, RTP-Schutz, Firewall, SSH)
deploy/ops.sh update      # Sicherung, neue Images + git pull, Neustart; bei Fehler automatischer Rücksprung
deploy/ops.sh rollback    # zurück auf den Stand vor dem letzten Update
deploy/ops.sh backup      # .env, secrets/, conf/ und Einstellungen der Weboberfläche (letzte 10 in backups/)
deploy/ops.sh log gui     # Logs fortlaufend (freeswitch oder gui)
deploy/ops.sh logs 100    # letzte Zeilen beider Dienste ohne Farben (für Skripte)
```

Die Container laufen mit `read_only`, `no-new-privileges` und ohne Linux-Capabilities (FreeSWITCH nur mit den wenigen, die der Start braucht). Die Weboberfläche läuft in einem distroless-Image als Benutzer 10001. Die GitHub Action prüft jeden Push (fmt, clippy, Tests, shellcheck, XML) und legt die Images auf `ghcr.io/mozilla0/freeswitch-teams` und `ghcr.io/mozilla0/freeswitch-teams-gui` ab (Tags `latest`, Version, `sha-…`).

```bash
# Konsole
docker exec -it freeswitch-teams fs_cli

# Status
docker exec freeswitch-teams fs_cli -x "sofia status"
docker exec freeswitch-teams fs_cli -x "sofia status gateway provider"
docker exec freeswitch-teams fs_cli -x "sofia status gateway msteams1"
docker exec freeswitch-teams fs_cli -x "show calls"

# SIP-Trace einschalten / ausschalten
docker exec freeswitch-teams fs_cli -x "sofia global siptrace on"
docker exec freeswitch-teams fs_cli -x "sofia global siptrace off"

# Dialplan nach Änderungen neu laden (ohne Neustart)
docker exec freeswitch-teams fs_cli -x "reloadxml"

# Update auf neue Versionen (Build-Argumente im Dockerfile)
docker compose build --pull && docker compose up -d
```

Gesprächsfluss im Überblick:

| Richtung | Kontext | Ablauf |
|---|---|---|
| Provider → Teams | `from-provider` | Nummer und Absender nach E.164, Bridge an `msteams1` → `msteams2` → `msteams3` |
| Teams → Provider | `from-teams` | Mehrwertnummern sperren, Nummer und Absender nach `PROVIDER_NUMBER_FORMAT`, Bridge an `provider` |
| Weiterleitung aus Teams | `refer` | Neuer Anruf an die Refer-To-URI bei Microsoft, Referred-By wird mitgeschickt |

FreeSWITCH wird mit einem kleinen Patch gebaut (`docker/patches/`): Leitet Teams an einen Teams-Benutzer weiter, fehlt in der Refer-To-URI der Benutzerteil. Ungepatcht bestätigt FreeSWITCH ein solches REFER mit 202, führt es aber nie aus.

## Fehlersuche

| Problem | Ursache / Lösung |
|---|---|
| SBC in Teams inaktiv, keine OPTIONS | Firewall auf 5061, FQDN nicht im Zertifikat, Kette unvollständig. Log nach `TLS` durchsuchen |
| Microsoft antwortet nicht auf OPTIONS | Im Contact-Header steht eine IP statt des FQDN, oder die Domain ist im Tenant nicht verifiziert. Mit SIP-Trace prüfen |
| `tls_verify` schlägt fehl | Zeit auf dem Host prüfen (NTP). Zum Eingrenzen kurz `TLS_VERIFY_POLICY=none` setzen |
| Provider-Gateway `FAIL_WAIT` | Zugangsdaten, `PROVIDER_REALM`/`PROVIDER_PROXY`, ausgehende Verbindung zum Provider |
| Eingehende Anrufe kommen nicht an | `PROVIDER_ALLOWED_CIDRS` zu eng, Zielnummer in unbekanntem Format (Log: «Unbekannte Zielnummer») |
| Kein Ton | RTP-Ports in der Firewall, `PUBLIC_IP` falsch, NAT ohne 1:1-Weiterleitung |
| Ton nur in eine Richtung | Unter «Gespräche» zeigt die Spalte «Ton», von welcher Seite nichts ankommt («kein Ton von Teams» bzw. «kein Ton vom Provider»); der Verlauf merkt sich das. Kommt von einer Seite nichts, blockiert meist eine Firewall (Host, Hoster oder Provider) UDP 40000–40999 von dieser Seite, oder die Gegenseite schickt den Ton an eine falsche Adresse (`PUBLIC_IP` prüfen) |
| Teams zeigt den Anrufer ohne +41 | Der Provider schickt die nationale Nummer als Anzeigenamen. Ab 0.10.0 ersetzt der SBC einen reinen Ziffern-Namen durch die Nummer im Format +41… |
| Absender wird vom Provider abgelehnt | `PROVIDER_NUMBER_FORMAT` oder `PROVIDER_CALLER_ID_IN_FROM` anpassen; die Nummer muss zum Trunk gehören |
| Weiterleitung schlägt fehl | Log nach «Weiterleitung» durchsuchen; Ziel und x-m/x-t-Parameter mit SIP-Trace prüfen. Weiterleitung an einen Teams-Benutzer mit Stille und danach Fehler 481: auf 0.14.1 oder neuer aktualisieren |
| Weboberfläche: «Anmeldung ohne MFA ist nicht erlaubt (Methoden: pwd)» | Entra ID hat für diese Anmeldung keine MFA verlangt (z. B. Security Defaults mit gemerkter Sitzung). Conditional-Access-Richtlinie einrichten: Zielressource = die App des SBC, Gewähren = «Multi-Faktor-Authentifizierung erforderlich» bzw. eine Authentifizierungsstärke. Danach neu anmelden |
| Weboberfläche: «hat keine Rolle» | Benutzer/Gruppe in Entra ID der App-Rolle `SBC.Admin` oder `SBC.Reader` zuweisen |
| Weboberfläche: AADSTS700027 / invalid_client | Zertifikat nicht (oder ein anderes) in der App-Registrierung hochgeladen; Fingerabdruck mit `deploy/ops.sh status` vergleichen |
| Weboberfläche: AADSTS50011 (Redirect URI) | `GUI_PUBLIC_URL` stimmt nicht mit der Umleitungs-URI in der App-Registrierung überein |
| Weboberfläche: nach der Anmeldung wieder Login | Seite wird nicht über `https://` aufgerufen (Secure-Cookie) oder `GUI_PUBLIC_URL` falsch |
| Weboberfläche: Log bleibt leer | Reverse Proxy puffert Server-Sent Events |
| Weboberfläche: `invalid_resource` (AADSTS500011) | In der App-Registrierung fehlt die Anwendungs-ID-URI `api://<client-id>` oder der Bereich `access` («Eine API verfügbar machen») |
| Reverse Proxy: «Gateway Timeout» | Proxy erreicht `GUI_BIND` nicht: Bind-Adresse prüfen (`ss -lntp \| grep 8088`), bei `ufw` Docker-Netze freigeben |
| Reverse Proxy: «404 page not found» | Für den Namen gibt es keine HTTPS-Route; bei Pangolin «TLS aktivieren» der Ressource einschalten |
| FreeSWITCH-Container startet ständig neu | Log: «Zertifikat nicht lesbar» – SIP/TLS-Zertifikat fehlt oder Pfade in der `.env` falsch (Abschnitt «Zertifikat») |
| Log: «Warte auf Netz» bzw. «Netz … nicht bereit» | Der Server hat noch keine Standardroute oder DNS löst `sip.pstnhub.microsoft.com` bzw. `SBC_FQDN` nicht auf. Der Container versucht es selbst weiter; bleibt es dabei, Netz und DNS auf dem Host prüfen. Wartezeit: `NETWORK_WAIT_SECONDS` |
| Gateway `provider` registriert, Anrufzähler bleibt 0 | INVITE kommt nicht an: Port `PROVIDER_SIP_PORT` in Cloud-Firewall, `ufw` und `PROVIDER_ALLOWED_CIDRS` prüfen |
| `Grant-CsOnlineVoiceRoutingPolicy`: «not found» | `teams-setup.ps1` noch nicht ausgeführt |

## Getestet

| Bereich | Stand |
|---|---|
| Provider | Schweizer SIP-Trunk mit Registrierung über UDP, Nummern im E.164-Format |
| Teams | Direct Routing, SIP-OPTIONS zu allen drei Microsoft-Proxys, Anrufe Provider → Teams und Teams → Provider mit SRTP, Telefonzentrale mit Ressourcenkonto, Weiterleitungen eines Telefonie-Bots an Teams-Benutzer |
| Zertifikat SIP/TLS | Let's Encrypt, übernommen aus Traefik (Pangolin) mit `tls-from-traefik.sh` |
| Weboberfläche | Anmeldung über Entra ID mit MFA, Rollen Admin und Leser, Betrieb hinter Pangolin |
| Betrieb | Debian auf einer VPS mit ufw und Cloud-Firewall, Images aus ghcr.io |

## Bekannte Einschränkungen

- Kein zertifizierter SBC (siehe oben)
- Kein Media Bypass, keine Local Media Optimization
- Rückfragen mit Übergabe (Consultative Transfer) über den SBC sind ungetestet
- Notrufe: Der Standort für Notrufe richtet sich nach der Adresse, die beim Provider hinterlegt ist
- Rufnummern-Normalisierung ist auf Schweizer Nummern ausgelegt (9 Stellen nach der `0`). Für andere Länder `conf/dialplan/sbc.xml` anpassen
- Ein Provider-Trunk pro Installation

## Aufbau des Repos

```
docker/
  Dockerfile          FreeSWITCH aus dem Quellcode (sofia-sip, spandsp, FreeSWITCH)
  patches/            kleine Korrekturen an FreeSWITCH, beim Build angewendet
  modules.conf        Gebaute Module
  entrypoint.sh       Start im Container
  fs-prepare.sh       Erzeugt Konfiguration aus .env und Weboberfläche, bereitet TLS auf
  reload-tls.sh       Zertifikatswechsel ohne Gesprächsabbruch
  healthcheck.sh      Docker-Healthcheck
  wait-network.sh     wartet beim Start auf Netz und DNS
conf/
  freeswitch.xml, vars.xml
  autoload_configs/   Module, Kern, ACLs, Logging, Event Socket
  sip_profiles/       teams.xml, provider.xml
  dialplan/sbc.xml    Gesprächslenkung
  templates/          Vorlagen für die erzeugten Teile
gui/
  Dockerfile          Weboberfläche (Rust, distroless)
  src/                Server: Event Socket, API, Entra-ID-Anmeldung, Einstellungen, Version
  web/                Oberfläche (HTML, CSS, JavaScript, Logo, Schrift Sora)
deploy/
  install.sh          Erstinstallation (interaktiv)
  ops.sh              status | update | rollback | backup | log
scripts/
  firewall.sh               nftables-Regeln
  certbot-deploy-hook.sh    Hook für die Zertifikatserneuerung (SIP/TLS)
  tls-from-traefik.sh       SIP/TLS-Zertifikat aus der acme.json von Traefik übernehmen
  gui-cert.sh               Zertifikat der Weboberfläche für Entra ID erzeugen
  entra-app.ps1             App-Registrierung in Entra ID
  teams-setup.ps1           Teams-Konfiguration per PowerShell
  sharepoint-setup.ps1      SharePoint-Site und Bibliothek für Aufzeichnungen
sounds/                     eigene Ansagen und Wartemusik (siehe sounds/README.md)
assets/                     Logo (SVG) und Entra-App-Logo (PNG 215×215)
CHANGELOG.md                Änderungen; oberste Version = App-Version
```

## Lizenz

FreeSWITCH steht unter der MPL 1.1, die Schrift Sora unter der SIL Open Font License 1.1 (`gui/web/fonts/OFL.txt`). Konfiguration, Skripte und Weboberfläche in diesem Repo stehen unter der **GNU Affero General Public License v3.0** (`LICENSE`, SPDX `AGPL-3.0-only`). Wer den SBC verändert und anderen über ein Netzwerk zur Verfügung stellt (z. B. als gehosteten Dienst), muss den geänderten Quellcode diesen Nutzern ebenfalls zugänglich machen.
