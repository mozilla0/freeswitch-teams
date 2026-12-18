# freeswitch-teams

FreeSWITCH als Session Border Controller (SBC) zwischen **Microsoft Teams Direct Routing** und einem **beliebigen SIP-Trunk mit Registrierung**. Läuft als Docker-Container auf einem Linux-Server oder einer VPS, mit einer Weboberfläche in Rust für Status, Gespräche, Log und Einstellungen.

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

> **Hinweis:** FreeSWITCH ist kein von Microsoft zertifizierter SBC. Microsoft leistet für Direct Routing mit nicht zertifizierten SBCs keinen Support. Für produktive Kundenumgebungen ist ein zertifizierter SBC die sicherere Wahl.

## Funktionen

- SIP über TLS 1.2/1.3 und SRTP (SDES) Richtung Teams, RTP Richtung Provider
- FQDN im Contact-Header und in den OPTIONS-Pings (Pflicht für Direct Routing)
- Ausfallsicherheit über alle drei Microsoft-Proxys
- Registrierung beim Provider mit Benutzer und Passwort, SIP über UDP, TCP oder TLS
- Rufnummern-Normalisierung: eingehend nach E.164 (+41…), ausgehend im Format, das der Provider erwartet
- Weiterleitungen aus Teams (REFER) werden im SBC aufgelöst
- Sperre für Mehrwertnummern (0900/0901/0906)
- Zugriff nur von den Microsoft-Netzen bzw. den Netzen des Providers
- Zertifikat aus beliebigem ACME-Client (z. B. certbot), Wechsel ohne Gesprächsabbruch
- Konfiguration über eine `.env`, Provider-Einstellungen zusätzlich über die Weboberfläche
- Media Bypass ist bewusst ausgeschaltet (FreeSWITCH unterstützt die ICE-Lite-Rolle für Teams nicht sauber)

## Voraussetzungen

| Was | Details |
|---|---|
| Server | Linux mit Docker und Docker Compose, öffentliche IPv4-Adresse (ohne NAT am einfachsten) |
| Ressourcen | 1 vCPU und 512 MB RAM reichen für einige gleichzeitige Gespräche |
| FQDN | z. B. `sbc.example.ch`, A-Record auf die öffentliche IP. Die Domain muss im M365-Tenant verifiziert sein. |
| Zertifikat | Öffentlich vertrauenswürdig (Let's Encrypt geht), FQDN im CN oder SAN |
| Teams | Lizenzen *Teams Phone* und *Microsoft Teams* für jeden Benutzer |
| SIP-Trunk | Trunk mit Registrierung (Benutzername und Passwort) |
| Firewall | siehe [Firewall](#firewall) |

## Schnellstart

```bash
git clone https://github.com/mozilla0/freeswitch-teams.git
cd freeswitch-teams
cp .env.example .env
chmod 600 .env
nano .env                 # SBC_FQDN, Zertifikat, Provider-Zugangsdaten, ESL_PASSWORD

docker compose build
# Passwort für die Weboberfläche setzen (Ausgabe in die .env übernehmen)
docker compose run --rm -it gui hash-password

docker compose up -d
docker compose logs -f
```

Der erste Build kompiliert FreeSWITCH aus dem Quellcode und dauert 10–20 Minuten. Danach die Firewall einrichten ([Firewall](#firewall)), die Weboberfläche veröffentlichen ([Weboberfläche](#weboberfläche)) und Teams konfigurieren ([Teams einrichten](#teams-einrichten)).

## Konfiguration (.env)

| Variable | Standard | Beschreibung |
|---|---|---|
| `SBC_FQDN` | – | FQDN des SBC (Pflicht) |
| `PUBLIC_IP` | leer | Öffentliche IP für RTP. Leer = `SBC_FQDN` per DNS auflösen |
| `LOCAL_IP` | leer | Lokale Bind-Adresse. Leer = automatisch |
| `TEAMS_TLS_PORT` | `5061` | SIP/TLS-Port Richtung Teams |
| `RTP_START_PORT` / `RTP_END_PORT` | `40000` / `40999` | RTP-Portbereich |
| `MAX_SESSIONS` | `50` | Höchstzahl Gesprächsbeine (1 Gespräch = 2 Beine) |
| `DEFAULT_COUNTRY_CODE` | `41` | Für die Umwandlung von `0…` nach `+41…` |
| `BLOCK_PREMIUM` | `true` | 0900/0901/0906 sperren |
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
| `ESL_PASSWORD` | – | Passwort für den Event Socket (nur lokal, Pflicht) |
| `GUI_BIND` | `127.0.0.1:8088` | Adresse der Weboberfläche |
| `GUI_USER` / `GUI_PASSWORD_HASH` | `admin` / – | Anmeldung an der Weboberfläche (Hash mit `hash-password` erzeugen) |
| `GUI_SESSION_SECRET` | leer | Schlüssel für Sitzungs-Cookies (min. 32 Zeichen). Leer = zufällig pro Start |
| `GUI_SESSION_HOURS` | `12` | Sitzungsdauer |
| `GUI_COOKIE_SECURE` | `true` | `false` nur zum Testen ohne HTTPS |
| `GUI_LOG_LEVEL` | `info` | Detailgrad in der Log-Ansicht |

Die Konfiguration unter `conf/` ist in den Container gemountet. Nach Änderungen reicht `docker compose restart freeswitch`.

### Netze des Providers

Die IP-Adressen der Provider-Server stehen meist in der Doku des Providers (Stichwort «Firewall-Regeln»). Trag die Netze in `PROVIDER_ALLOWED_CIDRS` ein, z. B. `198.51.100.0/27,203.0.113.8/31`. Zum Prüfen hilft nach dem ersten eingehenden Anruf ein SIP-Trace (`sofia global siptrace on`).

## Weboberfläche

Die Weboberfläche ist ein eigener Container (`gui`), geschrieben in Rust (axum). Sie spricht über den Event Socket mit FreeSWITCH und braucht keine weiteren Dienste.

| Bereich | Inhalt |
|---|---|
| Übersicht | Version, Laufzeit, Gesprächsbeine, Zertifikat mit Restlaufzeit, Gateways (erreichbar, registriert, Ping, Anrufzähler), SIP-Profile, Aktionen (Provider neu registrieren, Dialplan neu laden, SIP-Trace, Profile neu starten) |
| Gespräche | Aktive Gespräche mit Richtung, Nummern, Dauer, Codec und SRTP-Status; Gespräch beenden |
| Log | FreeSWITCH-Log live, mit Filter, Anhalten und Mitlaufen |
| Einstellungen | Provider-Zugang, Rufnummernformat, erlaubte Netze, Ländervorwahl, Mehrwertnummern-Sperre, Loglevel, TLS-Prüfung |

**Einstellungen:** Werte aus der Weboberfläche werden im gemeinsamen Volume `sbc-shared` gespeichert und haben Vorrang vor der `.env`. Wirksam werden sie mit «Übernehmen»: FreeSWITCH beendet sich (sofort oder sobald keine Gespräche mehr laufen), Docker startet den Container neu, und die Konfiguration wird mit den neuen Werten erzeugt. «Auf .env zurücksetzen» verwirft alle Werte aus der Weboberfläche. FQDN, Ports und Zertifikat werden nur in der `.env` gepflegt. `scripts/firewall.sh` liest weiterhin die `.env`.

**Sicherheit:**
- Anmeldung mit Argon2-Passwort-Hash, signiertes Sitzungs-Cookie (`HttpOnly`, `SameSite=Strict`, `Secure`)
- Schutz gegen CSRF über `SameSite=Strict` und einen Pflicht-Header bei schreibenden Anfragen
- Strenge Content-Security-Policy, keine externen Skripte oder Schriften
- Fehlversuche bei der Anmeldung werden gebremst
- Lauscht standardmässig nur auf `127.0.0.1:8088`

**Veröffentlichen:** Die Weboberfläche nie direkt ins Internet stellen, sondern über einen Reverse Proxy mit HTTPS. Beispiel Caddy:

```
sbc-admin.example.ch {
    reverse_proxy 127.0.0.1:8088
}
```

Mit Pangolin, Traefik oder nginx funktioniert es gleich (Ziel `http://127.0.0.1:8088`). Wichtig: Der Proxy darf Server-Sent Events nicht puffern (Log-Ansicht). Bei nginx dafür `proxy_buffering off;` setzen. Zusätzlicher Schutz über die Anmeldung des Proxys (z. B. SSO) ist empfehlenswert.

**Ohne Proxy testen:** per SSH-Tunnel `ssh -L 8088:127.0.0.1:8088 server` und im Browser `http://localhost:8088` öffnen. Dafür `GUI_COOKIE_SECURE=false` setzen.

## Zertifikat

FreeSWITCH braucht den FQDN als öffentlich vertrauenswürdiges Zertifikat. Woher es kommt, spielt keine Rolle: Beim Start werden `TLS_FULLCHAIN` und `TLS_PRIVKEY` gelesen und in das Format umgewandelt, das FreeSWITCH erwartet (`agent.pem`, `cafile.pem` mit Zwischenzertifikaten und den System-CAs für die Prüfung von Microsoft).

### Beispiel mit certbot und DNS-Challenge

Läuft auf Port 80 schon ein Reverse Proxy, ist die DNS-Challenge am einfachsten. Beispiel für DNS bei Infomaniak:

```bash
sudo apt install certbot python3-pip
sudo pip install --break-system-packages certbot-dns-infomaniak
echo "dns_infomaniak_token = DEIN_API_TOKEN" | sudo tee /etc/letsencrypt/infomaniak.ini
sudo chmod 600 /etc/letsencrypt/infomaniak.ini

sudo certbot certonly --authenticator dns-infomaniak \
  --dns-infomaniak-credentials /etc/letsencrypt/infomaniak.ini \
  -d sbc.example.ch
```

Für andere DNS-Anbieter gibt es entsprechende certbot-Plugins. Ist Port 80 frei, geht auch `certbot certonly --standalone -d sbc.example.ch`.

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
- Provider-Ports nur aus `PROVIDER_ALLOWED_CIDRS` (falls gesetzt)
- RTP-Bereich offen (FreeSWITCH nimmt RTP nur für aktive Gespräche an)
- Event Socket (8021) nie von aussen

Hat der Anbieter eine eigene Cloud-Firewall (z. B. im Kundenportal der VPS), müssen dort dieselben Ports offen sein. Port 5060 bleibt geschlossen, so laufen die meisten SIP-Scanner ins Leere. Auf Routern davor SIP-ALG ausschalten.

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

## Betrieb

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

## Fehlersuche

| Problem | Ursache / Lösung |
|---|---|
| SBC in Teams inaktiv, keine OPTIONS | Firewall auf 5061, FQDN nicht im Zertifikat, Kette unvollständig. Log nach `TLS` durchsuchen |
| Microsoft antwortet nicht auf OPTIONS | Im Contact-Header steht eine IP statt des FQDN, oder die Domain ist im Tenant nicht verifiziert. Mit SIP-Trace prüfen |
| `tls_verify` schlägt fehl | Zeit auf dem Host prüfen (NTP). Zum Eingrenzen kurz `TLS_VERIFY_POLICY=none` setzen |
| Provider-Gateway `FAIL_WAIT` | Zugangsdaten, `PROVIDER_REALM`/`PROVIDER_PROXY`, ausgehende Verbindung zum Provider |
| Eingehende Anrufe kommen nicht an | `PROVIDER_ALLOWED_CIDRS` zu eng, Zielnummer in unbekanntem Format (Log: «Unbekannte Zielnummer») |
| Kein Ton | RTP-Ports in der Firewall, `PUBLIC_IP` falsch, NAT ohne 1:1-Weiterleitung |
| Absender wird vom Provider abgelehnt | `PROVIDER_NUMBER_FORMAT` oder `PROVIDER_CALLER_ID_IN_FROM` anpassen; die Nummer muss zum Trunk gehören |
| Weiterleitung schlägt fehl | Log nach «Weiterleitung» durchsuchen; Ziel und x-m/x-t-Parameter mit SIP-Trace prüfen |
| Weboberfläche: Anmeldung klappt, danach wieder Login | Kein HTTPS, aber `GUI_COOKIE_SECURE=true` |
| Weboberfläche: Log bleibt leer | Reverse Proxy puffert Server-Sent Events |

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
  modules.conf        Gebaute Module
  entrypoint.sh       Start im Container
  fs-prepare.sh       Erzeugt Konfiguration aus .env und Weboberfläche, bereitet TLS auf
  reload-tls.sh       Zertifikatswechsel ohne Gesprächsabbruch
  healthcheck.sh      Docker-Healthcheck
conf/
  freeswitch.xml, vars.xml
  autoload_configs/   Module, Kern, ACLs, Logging, Event Socket
  sip_profiles/       teams.xml, provider.xml
  dialplan/sbc.xml    Gesprächslenkung
  templates/          Vorlagen für die erzeugten Teile
gui/
  Dockerfile          Weboberfläche (Rust)
  src/                Server: Event Socket, API, Anmeldung, Einstellungen
  web/                Oberfläche (HTML, CSS, JavaScript, ohne Abhängigkeiten)
scripts/
  firewall.sh               nftables-Regeln
  certbot-deploy-hook.sh    Hook für die Zertifikatserneuerung
  teams-setup.ps1           Teams-Konfiguration per PowerShell
```

## Lizenz

FreeSWITCH steht unter der MPL 1.1. Die Konfiguration, Skripte und die Weboberfläche in diesem Repo dürfen frei verwendet und angepasst werden.
