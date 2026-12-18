# freeswitch-teams

FreeSWITCH als Session Border Controller (SBC) zwischen **Microsoft Teams Direct Routing** und dem SIP-Trunk von **peoplefone**. Läuft als Docker-Container auf einem Linux-Server oder einer VPS.

```
Teams (sip/sip2/sip3.pstnhub.microsoft.com)
        │  SIP/TLS 5061 · SRTP
        ▼
┌──────────────────────────────┐
│ FreeSWITCH                   │
│  Profil «teams»   ◄──► Profil «peoplefone»
│  (B2BUA, Nummernumschreibung, REFER)
└──────────────────────────────┘
        │  SIP/UDP 5080 (oder TLS) · RTP, Registrierung
        ▼
peoplefone (sip.peoplefone.ch)
```

> **Hinweis:** FreeSWITCH ist kein von Microsoft zertifizierter SBC. Microsoft leistet für Direct Routing mit nicht zertifizierten SBCs keinen Support. Für produktive Kundenumgebungen ist ein zertifizierter SBC die sicherere Wahl.

## Funktionen

- SIP über TLS 1.2/1.3 und SRTP (SDES) Richtung Teams, RTP Richtung peoplefone
- FQDN im Contact-Header und in den OPTIONS-Pings (Pflicht für Direct Routing)
- Ausfallsicherheit über alle drei Microsoft-Proxys
- Registrierung bei peoplefone mit Benutzer und Passwort
- Rufnummern-Normalisierung: eingehend nach E.164 (+41…), ausgehend im Format, das peoplefone erwartet
- Weiterleitungen aus Teams (REFER) werden im SBC aufgelöst
- Sperre für Mehrwertnummern (0900/0901/0906)
- Zugriff nur von den Microsoft-Netzen bzw. den peoplefone-Netzen
- Zertifikat aus beliebigem ACME-Client (z. B. certbot), Wechsel ohne Gesprächsabbruch
- Gesamte Konfiguration über eine `.env`
- Media Bypass ist bewusst ausgeschaltet (FreeSWITCH unterstützt die ICE-Lite-Rolle für Teams nicht sauber)

## Voraussetzungen

| Was | Details |
|---|---|
| Server | Linux mit Docker und Docker Compose, öffentliche IPv4-Adresse (ohne NAT am einfachsten) |
| Ressourcen | 1 vCPU und 512 MB RAM reichen für einige gleichzeitige Gespräche |
| FQDN | z. B. `sbc.example.ch`, A-Record auf die öffentliche IP. Die Domain muss im M365-Tenant verifiziert sein. |
| Zertifikat | Öffentlich vertrauenswürdig (Let's Encrypt geht), FQDN im CN oder SAN |
| Teams | Lizenzen *Teams Phone* und *Microsoft Teams* für jeden Benutzer |
| peoplefone | SIP-Trunk mit Benutzername und Passwort aus dem Portal |
| Firewall | TCP 5061 von `52.112.0.0/14` und `52.122.0.0/15`, UDP 40000–40999 (RTP), peoplefone-Ports |

## Schnellstart

```bash
git clone https://github.com/mozilla0/freeswitch-teams.git
cd freeswitch-teams
cp .env.example .env
chmod 600 .env
nano .env                 # SBC_FQDN, Zertifikatspfade, peoplefone-Zugangsdaten, ESL_PASSWORD

docker compose build      # baut FreeSWITCH aus dem Quellcode (10–20 Minuten)
docker compose up -d
docker compose logs -f
```

Danach die Firewall einrichten ([Firewall](#firewall)) und Teams konfigurieren ([Teams einrichten](#teams-einrichten)).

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
| `PF_USERNAME` / `PF_PASSWORD` | – | peoplefone-Zugangsdaten (Pflicht) |
| `PF_REALM` | `sip.peoplefone.ch` | Realm/Domain |
| `PF_PROXY` | `sip.peoplefone.ch` | Server; für TLS `sips.peoplefone.ch:5061` |
| `PF_TRANSPORT` | `udp` | `udp`, `tcp` oder `tls` |
| `PF_SIP_PORT` / `PF_TLS_PORT` | `5080` / `5081` | Lokale Ports Richtung peoplefone |
| `PF_NUMBER_FORMAT` | `plus` | Format Richtung peoplefone: `plus` (+41…), `digits` (41…), `00` (0041…), `national` (0…) |
| `PF_CALLER_ID_IN_FROM` | `true` | Absendernummer im From-Header |
| `PF_ALLOWED_CIDRS` | leer | Netze von peoplefone, kommagetrennt. Leer = alle (nicht empfohlen) |
| `ESL_PASSWORD` | – | Passwort für `fs_cli` (nur lokal, Pflicht) |

Die Konfiguration unter `conf/` ist in den Container gemountet. Nach Änderungen reicht `docker compose restart`.

### Welche Netze nutzt peoplefone?

Die IP-Adressen der peoplefone-Server bekommst du beim peoplefone-Support oder ermittelst sie mit `dig +short sip.peoplefone.ch`. Am zuverlässigsten ist ein Blick ins Log nach dem ersten eingehenden Anruf (`sofia global siptrace on`). Trag die Netze in `PF_ALLOWED_CIDRS` ein und starte neu.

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

`scripts/firewall.sh` legt eine eigene nftables-Tabelle an und lässt die übrigen Regeln des Hosts in Ruhe:

```bash
scripts/firewall.sh --print     # Regeln anzeigen
sudo scripts/firewall.sh        # anwenden
sudo scripts/firewall.sh --remove
```

- TCP `TEAMS_TLS_PORT` nur von den Microsoft-Netzen
- peoplefone-Ports nur aus `PF_ALLOWED_CIDRS` (falls gesetzt)
- RTP-Bereich offen
- Event Socket (8021) nie von aussen

Hat der Anbieter eine eigene Cloud-Firewall (z. B. im Kundenportal der VPS), müssen dort dieselben Ports offen sein. Port 5060 bleibt geschlossen, so laufen die meisten SIP-Scanner ins Leere.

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

Das Skript lässt sich mehrfach ausführen und aktualisiert vorhandene Objekte. Ob der SBC verbunden ist, siehst du nach einigen Minuten im Teams Admin Center unter *Sprache › Direct Routing* (SIP-Optionen-Status «Aktiv»).

## Betrieb

```bash
# Konsole
docker exec -it freeswitch-teams fs_cli

# Status
docker exec freeswitch-teams fs_cli -x "sofia status"
docker exec freeswitch-teams fs_cli -x "sofia status gateway peoplefone"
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
| peoplefone → Teams | `from-peoplefone` | Nummer und Absender nach E.164, Bridge an `msteams1` → `msteams2` → `msteams3` |
| Teams → peoplefone | `from-teams` | Mehrwertnummern sperren, Nummer und Absender nach `PF_NUMBER_FORMAT`, Bridge an `peoplefone` |
| Weiterleitung aus Teams | `refer` | Neuer Anruf an die Refer-To-URI bei Microsoft, Referred-By wird mitgeschickt |

## Fehlersuche

| Problem | Ursache / Lösung |
|---|---|
| SBC in Teams inaktiv, keine OPTIONS | Firewall auf 5061, FQDN nicht im Zertifikat, Kette unvollständig. Log: `docker compose logs` nach `TLS` durchsuchen |
| Microsoft antwortet nicht auf OPTIONS | Im Contact-Header steht eine IP statt des FQDN, oder die Domain ist im Tenant nicht verifiziert. Mit `siptrace on` prüfen |
| `tls_verify` schlägt fehl | Zeit auf dem Host prüfen (NTP). Zum Eingrenzen kurz `TLS_VERIFY_POLICY=none` setzen |
| peoplefone-Gateway `FAIL_WAIT` | Zugangsdaten, `PF_REALM`/`PF_PROXY`, ausgehende Verbindung zum peoplefone-Server |
| Eingehende Anrufe kommen nicht an | `PF_ALLOWED_CIDRS` zu eng, Zielnummer in unbekanntem Format (Log: «Unbekannte Zielnummer») |
| Kein Ton | RTP-Ports in der Firewall, `PUBLIC_IP` falsch, NAT ohne 1:1-Weiterleitung |
| Absender wird von peoplefone abgelehnt | `PF_NUMBER_FORMAT` oder `PF_CALLER_ID_IN_FROM` anpassen; die Nummer muss zum Trunk gehören |
| Weiterleitung schlägt fehl | Log nach «Weiterleitung» durchsuchen; Ziel und x-m/x-t-Parameter mit `siptrace on` prüfen |

## Bekannte Einschränkungen

- Kein zertifizierter SBC (siehe oben)
- Kein Media Bypass, keine Local Media Optimization
- Rückfragen mit Übergabe (Consultative Transfer) über den SBC sind ungetestet
- Notrufe: Der Standort für Notrufe richtet sich nach der Adresse, die bei peoplefone hinterlegt ist
- Rufnummern-Normalisierung ist auf Schweizer Nummern ausgelegt (9 Stellen nach der `0`). Für andere Länder `conf/dialplan/sbc.xml` anpassen

## Aufbau des Repos

```
docker/
  Dockerfile          FreeSWITCH aus dem Quellcode (sofia-sip, spandsp, FreeSWITCH)
  modules.conf        Gebaute Module
  entrypoint.sh       Start im Container
  fs-prepare.sh       Erzeugt Konfiguration aus .env und bereitet TLS auf
  reload-tls.sh       Zertifikatswechsel ohne Gesprächsabbruch
  healthcheck.sh      Docker-Healthcheck
conf/
  freeswitch.xml, vars.xml
  autoload_configs/   Module, Kern, ACLs, Logging, Event Socket
  sip_profiles/       teams.xml, peoplefone.xml
  dialplan/sbc.xml    Gesprächslenkung
  templates/          Vorlagen für die aus .env erzeugten Teile
scripts/
  firewall.sh               nftables-Regeln
  certbot-deploy-hook.sh    Hook für die Zertifikatserneuerung
  teams-setup.ps1           Teams-Konfiguration per PowerShell
```

## Lizenz

FreeSWITCH steht unter der MPL 1.1. Die Konfiguration und Skripte in diesem Repo dürfen frei verwendet und angepasst werden.
