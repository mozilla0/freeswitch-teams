# freeswitch-teams

[Deutsch](README.md) · **English**

FreeSWITCH as a session border controller (SBC) between **Microsoft Teams Direct Routing** and **any SIP trunk with registration**. Runs as a Docker container on a Linux server or VPS, with a web interface written in Rust for status, calls, log and settings. Sign-in to the web interface only via Microsoft Entra ID with MFA.

The web interface is available in German, English, French and Italian; the built-in recording announcement is in German. Number normalisation is designed for Switzerland and can be adapted in the dial plan.

```
Teams (sip/sip2/sip3.pstnhub.microsoft.com)
        │  SIP/TLS 5061 · SRTP
        ▼
┌─────────────────────────────────────────────┐
│ FreeSWITCH                                  │
│  profile "teams"  ◄──►  profile "provider"  │
│  (B2BUA, number rewriting, REFER)           │
│                                             │
│  web interface (Rust) ── Event Socket 8021  │
└─────────────────────────────────────────────┘
        │  SIP/UDP 5080 (or TCP/TLS) · RTP, registration
        ▼
SIP provider
```

## Screenshots

| | |
|---|---|
| ![Sign-in](docs/screenshots/anmeldung.png) | ![Overview](docs/screenshots/uebersicht.png) |
| **Sign-in** – Microsoft Entra ID with MFA only | **Overview** – FreeSWITCH, certificates, actions, gateways, SIP profiles |
| ![Calls](docs/screenshots/gespraeche.png) | ![Log](docs/screenshots/log.png) |
| **Calls** – active calls with codec and encryption per leg, hang up | **Log** – live FreeSWITCH log with filter |
| ![History](docs/screenshots/verlauf.png) | ![Settings](docs/screenshots/einstellungen.png) |
| **History** – call metadata of the last 30 days (admins only) | **Settings** – provider, numbers, system, explanation behind the info icon |
| ![Version](docs/screenshots/version.png) | |
| **Version** – build and changelog | |

Gateways, calls and history in the screenshots are sample data from a test environment.

> **Note:** FreeSWITCH is not an SBC certified by Microsoft. Microsoft does not support Direct Routing with non-certified SBCs. For production customer environments a certified SBC is the safer choice.

## Features

- SIP over TLS 1.2/1.3 and SRTP (SDES) towards Teams, RTP towards the provider
- FQDN in the Contact header and in the OPTIONS pings (required for Direct Routing)
- Failover across all three Microsoft proxies
- Registration with the provider using username and password, SIP over UDP, TCP or TLS
- Number normalisation: inbound to E.164 (+41…), outbound in the format the provider expects
- Transfers from Teams (REFER) are resolved in the SBC, including transfers to Teams users (REFER without a user part)
- Block for premium-rate numbers (0900/0901/0906)
- Access only from the Microsoft networks and the provider's networks
- Certificate from any ACME client (e.g. certbot), renewal without dropping calls
- Configuration through a `.env`, provider settings also through the web interface
- Media bypass is deliberately off (FreeSWITCH does not cleanly support the ICE-lite role for Teams)

## Requirements

| What | Details |
|---|---|
| Server | Linux with Docker and Docker Compose, public IPv4 address (easiest without NAT) – see [Server requirements](#server-requirements) |
| FQDN | e.g. `sbc.example.com`, A record pointing to the public IP. The domain must be verified in the M365 tenant. |
| Certificate | Publicly trusted (Let's Encrypt works), FQDN in CN or SAN |
| Teams | *Teams Phone* and *Microsoft Teams* licences for every user |
| SIP trunk | Trunk with registration (username and password) |
| Firewall | see [Firewall](#firewall) |

### Server requirements

A small virtual server (entry-level VPS) is enough. The SBC only relays the audio and encrypts it towards Teams (SRTP); as long as both sides use the same codec (G.711, the default), nothing is transcoded. The values are guidelines:

| | Minimum | Recommended |
|---|---|---|
| CPU | 1 vCPU | 2 vCPU |
| RAM | 1 GB | 2 GB |
| Disk | 10 GB | 20 GB, more if recordings are buffered locally |
| Concurrent calls | about 10 | about 25–50 (default `MAX_SESSIONS=50` = 25 calls) |
| Network | 100 kbit/s per call and direction | symmetric connection, low packet loss |

What else matters:

- **Fixed public IPv4 address** directly on the server (or 1:1 NAT). Teams and the provider must reach the SBC at this address; IPv6 is not needed
- **Location in Switzerland or the EU:** short paths to the European Microsoft data centres and to the provider keep latency low (ping to `sip.pstnhub.microsoft.com` ideally below 50 ms)
- **Hosting provider's firewall** (if any) freely configurable for TCP 5061, UDP/TCP 5080 and the RTP range
- **Linux** with a current Docker Engine and the Compose plugin, e.g. Debian 12/13 or Ubuntu 22.04/24.04 (x86_64)
- **Time via NTP:** important for TLS and, with two SBCs, for the node interface
- **No SIP ALG** or SIP "optimisation" in the network in front of the server
- For high availability two servers at **different locations**, ideally with different providers

The SBC coexists with other services on the same server (e.g. reverse proxy, other containers) as long as ports are not used twice. With many concurrent calls a dedicated server is worthwhile.

## Quick start

```bash
git clone https://github.com/mozilla0/freeswitch-teams.git
cd freeswitch-teams
sudo GHCR_PAT=… deploy/install.sh
```

`install.sh` asks for the most important values, creates the `.env`, generates passwords and the certificate for Entra ID (`secrets/entra.pem`), logs in to ghcr.io and starts the containers. Then:

1. Provide the certificate for SIP/TLS ([Certificate](#certificate))
2. Create the app registration in Entra ID ([Web interface › App registration](#app-registration))
3. Set up the firewall ([Firewall](#firewall)) and publish the web interface through the reverse proxy
4. Configure Teams ([Setting up Teams](#setting-up-teams))

To build yourself instead of using the images from ghcr.io: `docker compose build` (FreeSWITCH is compiled from source, 10–20 minutes).

## Configuration (.env)

| Variable | Default | Description |
|---|---|---|
| `SBC_FQDN` | – | FQDN of the SBC (required) |
| `PUBLIC_IP` | empty | Public IP for RTP. Empty = resolve `SBC_FQDN` via DNS |
| `LOCAL_IP` | empty | Local bind address. Empty = automatic |
| `TEAMS_TLS_PORT` | `5061` | SIP/TLS port towards Teams |
| `RTP_START_PORT` / `RTP_END_PORT` | `40000` / `40999` | RTP port range |
| `MAX_SESSIONS` | `50` | Maximum sessions; a call uses two (provider and Teams leg), 50 = 25 concurrent calls |
| `DEFAULT_COUNTRY_CODE` | `41` | For converting `0…` to `+41…` |
| `BLOCK_PREMIUM` | `true` | Block 0900/0901/0906 |
| `ALLOWED_COUNTRY_CODES` | `41,423,49,43,33,39` | Countries allowed for calls from Teams (empty = all) |
| `BLOCKED_PREFIXES` | `870,881,882,883,979,808` | Number ranges that are always blocked, international (`881`, `+4190`) or national (`0848`) |
| `MAX_CALLS_PER_USER` / `MAX_OUTBOUND_CALLS` | `2` / `10` | Concurrent outbound calls per caller / in total (0 = unlimited) |
| `MAX_CALL_MINUTES` | `240` | Maximum duration of an outbound call (0 = unlimited) |
| `FRAUD_ALERT_PER_HOUR` | `20` | Warning from this many international calls per hour (0 = off) |
| `ABUSE_ALERT_PER_HOUR` | `5` | Warning from this many calls rejected by the abuse protection per hour (0 = off) |
| `ALERT_MAIL_TO` / `ALERT_MAIL_FROM` | empty | Warnings also by e-mail (recipients comma-separated, sender mailbox), see "Warnings by e-mail" |
| `RTP_AUTO_ADJUST` | `safe` | Protection against RTP takeover: `safe` (only the source from the SDP), `off` (never re-learn), `on` (old behaviour, behind NAT only) |
| `HOLD_MUSIC` | `true` | Hold music for the Teams user when the other party puts the call on hold |
| `HOLD_MUSIC_TRACK` | `arpeggio` | Track: `arpeggio`, `klavier` or `eigene` (your own file) |
| `RECORDING_ANNOUNCEMENT_VOICE` | `maennlich` | Voice of the announcement: `maennlich` (male), `weiblich` (female) or `eigene` (your own file) |
| `TLS_VERIFY_POLICY` | `out` | Verify Microsoft's certificate (`none` only for troubleshooting) |
| `LOG_LEVEL` | `info` | `debug`, `info`, `notice`, `warning`, `err` |
| `TLS_HOST_DIR` | `/etc/letsencrypt` | Directory mounted into the container |
| `TLS_FULLCHAIN` / `TLS_PRIVKEY` | – | Paths to full chain and private key (required) |
| `PROVIDER_PROXY` | – | Provider's server, optionally with port (required) |
| `PROVIDER_USERNAME` / `PROVIDER_PASSWORD` | – | Trunk credentials (required) |
| `PROVIDER_REALM` | empty | Realm. Empty = host name from `PROVIDER_PROXY` |
| `PROVIDER_TRANSPORT` | `udp` | `udp`, `tcp` or `tls` |
| `PROVIDER_SIP_PORT` / `PROVIDER_TLS_PORT` | `5080` / `5081` | Local ports towards the provider |
| `PROVIDER_NUMBER_FORMAT` | `plus` | Format towards the provider: `plus` (+41…), `digits` (41…), `00` (0041…), `national` (0…) |
| `PROVIDER_CALLER_ID_IN_FROM` | `true` | Caller number in the From header |
| `PROVIDER_ALLOWED_CIDRS` | empty | Provider's networks, comma-separated. Empty = all (not recommended) |
| `PROVIDER_MEDIA_CIDRS` | empty | Provider's media servers for the host firewall. Set = RTP only from Microsoft and the provider |
| `ESL_PASSWORD` | – | Password for the Event Socket (local only, required) |
| `GUI_PUBLIC_URL` | – | Public address of the web interface (required, `https://`) |
| `GUI_BIND` | `127.0.0.1:8088` | Address the web interface listens on |
| `ENTRA_TENANT_ID` / `ENTRA_CLIENT_ID` | – | Tenant and application ID of the app registration (required) |
| `ENTRA_CERT_FILE` | `/run/secrets/entra_cert` | Certificate + private key (Docker secret from `secrets/entra.pem`) |
| `GUI_SESSION_SECRET` | empty | Key for session cookies (at least 32 characters). Empty = random per start |
| `GUI_LOG_LEVEL` | `info` | Level of detail in the log view |
| `IMAGE_TAG` | `latest` | Tag of the images on ghcr.io. Set a fixed version in production (e.g. `0.6.0`) |

The configuration under `conf/` is mounted into the container. After changes, `docker compose restart freeswitch` is enough.

### Provider networks

The IP addresses of the provider's servers are usually listed in the provider's documentation (keyword "firewall rules"). Enter the networks in `PROVIDER_ALLOWED_CIDRS`, e.g. `198.51.100.0/27,203.0.113.8/31`. A SIP trace after the first inbound call helps to check (`sofia global siptrace on`).

## Web interface

The web interface is a separate container (`gui`), written in Rust (axum). It talks to FreeSWITCH via the Event Socket.

| Section | Content |
|---|---|
| Overview | Version, uptime, active calls, certificates with remaining validity, gateways (reachable, registered, ping, call counter), SIP profiles, actions |
| Calls | Active calls with direction, numbers, duration, codec and encryption per leg; hang up a call |
| History | Metadata of finished calls (admins only), filter by period and number |
| Log | Live FreeSWITCH log with filter, pause and follow (admins only) |
| Settings | Provider access, number format, allowed networks, country code, premium-rate block, log level, TLS verification – each with an explanation behind the info icon |
| Version | Build details and changelog |

The web interface is available in German, English, French and Italian; the language can be chosen at the bottom of the sidebar and on the sign-in page. The changelog is in German.

### Call history

For every finished call the web interface stores the metadata: start, end, duration, direction, numbers, result (hangup cause, SIP status), who hung up, codec and SIP Call-ID, plus for each leg (provider and Teams) IP address, remote party (user agent), gateway, codecs, encryption, packet counts, lost packets and voice quality (MOS). Clicking a call shows these details. You can filter by number, direction, result, domestic/international (icon next to the external number), recorded calls and calls with an audio problem; "Als CSV exportieren" (export as CSV) downloads the filtered entries. Call content is never stored in the history.

- Storage: Docker volume `sbc-shared`, one file per day (`cdr/YYYY-MM-DD.jsonl`, readable only by the container user)
- Retention: `CDR_RETENTION_DAYS` in the `.env`, default and maximum **30 days**, `0` turns the history off. The web interface deletes older daily files automatically
- Visible only to `SBC.Admin`, because the history contains phone numbers (personal data). Inform employees about the retention if required

### Sign-in and roles

- Sign-in **only via Microsoft Entra ID** (OpenID Connect, authorization code with PKCE, nonce and state). No password login.
- **MFA is mandatory** and cannot be turned off. The `amr` claim in the access token of the app's own API scope `api://<client-id>/access` is checked (accepted: `mfa`, Windows Hello for Business, FIDO2/passkey).
- The app signs in to Entra ID **with a certificate only** (private_key_jwt, RFC 7523). A client secret is rejected at startup.
- **Roles:** `SBC.Reader` sees status, active calls (numbers truncated) and settings. `SBC.Admin` additionally sees the log and history with full numbers and may change settings, run actions and hang up calls. No role, no sign-in.
- Changes require a sign-in that is at most **30 minutes** old; otherwise the interface asks you to sign in again.
- Session as a `__Host-` cookie (HttpOnly, Secure, SameSite=Lax, signed), at most **8 hours**, ends after **60 minutes** of inactivity.
- Signing out deletes the session, blocks the cookie on the server until it expires (a copied cookie no longer works) and also signs out of Entra ID.
- Strict Content Security Policy without inline scripts and external sources, font embedded locally.

### App registration

Create the certificate on the server (`install.sh` already does this):

```bash
sudo scripts/gui-cert.sh          # secrets/entra.pem (private, stays on the server) and secrets/cert.pem (public)
```

Then create the app registration – on a machine with PowerShell 7 and `Microsoft.Graph`, with a copy of `secrets/cert.pem` (public part only):

```powershell
./scripts/entra-app.ps1 -PublicUrl https://sbc-admin.example.com -CertPath ./cert.pem `
  -AdminUpn anna@example.com -ReaderGroupId <object ID of a group>
```

The script takes care of:

- Redirect URIs `<GUI_PUBLIC_URL>/auth/callback` and `<GUI_PUBLIC_URL>/login` (sign-out)
- API scope `access` under `api://<client-id>` with admin consent (plus `openid`, `profile`)
- App roles `SBC.Admin` and `SBC.Reader`, "Assignment required" on, assignment of the given users and groups
- Certificate as the only credential – **do not create a client secret**
- App logo from `assets/entra-app-logo.png`

Without the script, in the Entra admin center (App registrations):

1. New registration, this tenant only, platform "Web", redirect URIs `<GUI_PUBLIC_URL>/auth/callback` and `<GUI_PUBLIC_URL>/login`
2. *Certificates & secrets*: upload `secrets/cert.pem`, do not create a secret
3. *Expose an API*: set the application ID URI `api://<client-id>` and add the scope `access` (admins and users). Without it, Entra rejects the sign-in with `invalid_resource` (AADSTS500011)
4. *API permissions*: My APIs › this app › `access`, plus Microsoft Graph `openid` and `profile`, then grant admin consent
5. *App roles*: `SBC.Admin` and `SBC.Reader` (users/groups)
6. *Enterprise applications* › this app: turn on "Assignment required", assign users or groups to the roles

Copy the resulting values `ENTRA_TENANT_ID` and `ENTRA_CLIENT_ID` into the `.env` and run `docker compose up -d gui`. Also recommended: a Conditional Access policy requiring MFA for the app.

### Renewing the certificate

The certificate is valid for 2 years. From 30 days before expiry the overview warns (admins), from 14 days in red; the log warns daily. `deploy/ops.sh status` also shows expiry date and thumbprint.

1. Back up the old certificate: `cp secrets/entra.pem secrets/entra.pem.alt`
2. Create a new one: `sudo FORCE=1 scripts/gui-cert.sh`
3. Upload `secrets/cert.pem` to the app registration **in addition** (keep the old one for now)
4. Switch over: `docker compose up -d gui`, test the sign-in
5. Delete the old certificate in Entra ID, delete `secrets/entra.pem.alt`

### From client secret to certificate

The web interface does not support client secrets. If the `.env` still contains a secret (`ENTRA_CLIENT_SECRET` or similar), the web interface does not start and `deploy/ops.sh update` aborts. To switch: create and upload a certificate (see above), remove the secret line from the `.env`, delete the secret in Entra ID, `docker compose up -d gui`.

### Publishing

Never expose the web interface directly to the internet; put a reverse proxy with HTTPS in front of it (address = `GUI_PUBLIC_URL`). The proxy must not buffer server-sent events (log view; with nginx `proxy_buffering off;`).

- Proxy directly on the host (Caddy, nginx): target `http://127.0.0.1:8088`
- Proxy in Docker (e.g. Pangolin/Traefik): set `GUI_BIND` to the IP of the Docker bridge (e.g. `172.17.0.1:8088`) and use `http://host.docker.internal:8088` or `http://172.17.0.1:8088` as the target in the proxy. `127.0.0.1` does not work here because the proxy runs in its own container. The firewall must block port 8088 from outside. If `ufw` is active, allow access from the Docker networks: `ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8088 proto tcp`.
- Pangolin: the resource's "Enable TLS" switch turns on HTTPS for visitors and must be **on**; the target itself stays `http`. If it is off, there is no route for `https://` (Traefik answers "404 page not found"). Turn off Pangolin's authentication – the web interface handles sign-in through Entra ID itself.

To test without a proxy: `GUI_PUBLIC_URL=http://localhost:8088`, SSH tunnel `ssh -L 8088:127.0.0.1:8088 server`, add the redirect URI `http://localhost:8088/auth/callback` to the app registration.

## Certificate

FreeSWITCH needs a publicly trusted certificate for the FQDN. Where it comes from does not matter: at startup `TLS_FULLCHAIN` and `TLS_PRIVKEY` are read and converted into the format FreeSWITCH expects (`agent.pem`, `cafile.pem` with intermediate certificates and the system CAs for verifying Microsoft).

### Example with certbot and DNS challenge

If a reverse proxy already uses port 80, the DNS challenge is the easiest. For most DNS providers there is a certbot plugin (`certbot-dns-<provider>`) that sets the TXT record through the provider's API:

```bash
sudo apt install certbot python3-pip
sudo pip install --break-system-packages certbot-dns-<provider>
# credentials as described in the plugin docs in /etc/letsencrypt/<provider>.ini, chmod 600

sudo certbot certonly --authenticator dns-<provider> \
  --dns-<provider>-credentials /etc/letsencrypt/<provider>.ini \
  -d sbc.example.com
```

If port 80 is free, `certbot certonly --standalone -d sbc.example.com` works too.

### Taking the certificate from Traefik (e.g. Pangolin)

If a Traefik reverse proxy uses port 80 and the DNS provider has no API, let Traefik obtain the certificate. The script takes it from there:

1. In the reverse proxy, create an HTTPS resource for `SBC_FQDN`, e.g. with target `http://172.17.0.1:8088`. The resource may block all access (rule "block access" for the path `/*`); Traefik still obtains and renews the certificate.
2. After one or two minutes, take it over and set up a daily timer:

```bash
sudo apt install -y jq
sudo scripts/tls-from-traefik.sh --install
```

The script looks for `acme.json` in the usual places (otherwise set `ACME_JSON=<path>`), stores certificate and key under `/etc/freeswitch-teams/tls`, adjusts `TLS_HOST_DIR`, `TLS_FULLCHAIN` and `TLS_PRIVKEY` in the `.env` and reloads FreeSWITCH when the certificate changes. The certbot hook below is then not needed.

### Automatic renewal

```bash
sudo install -m 0755 scripts/certbot-deploy-hook.sh \
  /etc/letsencrypt/renewal-hooks/deploy/freeswitch-teams.sh
```

The hook calls `reload-tls.sh` in the container. The script prepares the new certificate, waits until no calls are running (at most 2 hours) and then restarts the SIP profiles. To do it manually:

```bash
docker exec freeswitch-teams reload-tls.sh
```

## Firewall

| Direction | Protocol / port | Source |
|---|---|---|
| Teams → SBC | TCP `TEAMS_TLS_PORT` (5061) | `52.112.0.0/14`, `52.120.0.0/14` |
| Teams ↔ SBC (media) | UDP `RTP_START_PORT`–`RTP_END_PORT` | `52.112.0.0/14`, `52.120.0.0/14` (Microsoft side: ports 3478–3481, 49152–53247) |
| Provider → SBC | UDP/TCP `PROVIDER_SIP_PORT`, TCP `PROVIDER_TLS_PORT` | `PROVIDER_ALLOWED_CIDRS` |
| Provider ↔ SBC (media) | UDP `RTP_START_PORT`–`RTP_END_PORT` | provider's media servers |
| Web interface | TCP 8088 | local / reverse proxy only |

The Microsoft networks come from [Plan Direct Routing](https://learn.microsoft.com/microsoftteams/direct-routing-plan). Microsoft recommends allowing all Teams networks, not just the addresses resolved via DNS.

`scripts/firewall.sh` creates its own nftables table and leaves the host's other rules alone:

```bash
scripts/firewall.sh --print     # show rules
sudo scripts/firewall.sh        # apply
sudo scripts/firewall.sh --remove
```

- TCP `TEAMS_TLS_PORT` only from the Microsoft networks
- Provider ports only from `PROVIDER_ALLOWED_CIDRS` (if set; a value from the web interface takes precedence over the .env)
- RTP range only from the Microsoft networks, `PROVIDER_ALLOWED_CIDRS` and `PROVIDER_MEDIA_CIDRS` once `PROVIDER_MEDIA_CIDRS` is set; otherwise open (FreeSWITCH accepts RTP only for active calls)
- Event Socket (8021) never from outside

If `ufw` is also active on the host, it blocks the SBC ports regardless of this table. Then add the same rules there (`install.sh` points this out):

```bash
ufw allow from 52.112.0.0/14 to any port 5061 proto tcp
ufw allow from 52.120.0.0/14 to any port 5061 proto tcp
ufw allow from <provider network> to any port 5080      # for each network in PROVIDER_ALLOWED_CIDRS
ufw allow 40000:40999/udp
```

If the hosting provider has its own cloud firewall (e.g. in the VPS customer portal), the same ports must be open there. Port 5060 stays closed, so most SIP scanners find nothing. Turn off SIP ALG on routers in front of the server.

## Hold music

When the other party presses "hold" (e.g. on a mobile phone), the Teams user hears music instead of silence (`HOLD_MUSIC=true`, in the web interface under *Ansagen und Musik*). Under "Musikstück" (`HOLD_MUSIC_TRACK`) you can choose:

- **Melodie 1 (Arpeggio)** and **Melodie 2 (E-Piano)**: generated for this project and released as CC0 (`conf/sounds/wartemusik-*.wav`)
- **Eigene Datei** (your own file): upload in the web interface (WAV, MP3, M4A/AAC, OGG or FLAC, at most 25 MB and 2 minutes). It is converted and made slightly quieter; with two SBCs it is copied to the secondary node. For third-party music, check the rights for use as hold music.

Every option can be played in the settings. When the Teams user puts the call on hold, Teams plays its own hold music.

## Call recording

The SBC can record calls of selected Teams numbers and hand them over to an external recording system. It keeps the recordings itself only until the upload has succeeded.

> **Legal note (Switzerland, not legal advice):** Anyone who records a non-public conversation as a participant without the consent of the others commits an offence under **Art. 179ter of the Swiss Criminal Code**. Under **Art. 179quinquies** the only exceptions are calls with emergency, rescue and security services and business calls about **orders, assignments, reservations and similar transactions** – and these recordings may only be used as evidence. Recordings are also **personal data under the Data Protection Act (DSG)**: define the purpose and inform transparently (Art. 6 and 19 DSG), keep them only as long as necessary, restrict access and transfer data securely (Art. 8 DSG). Employees must be informed in advance; permanent monitoring of behaviour at the workplace is not allowed (Art. 26 ArGV 3). Keep the announcement before the recording switched on and have the use checked legally. Other countries have their own rules.

**How it works**

1. In the web interface under *Einstellungen › Gesprächsaufzeichnung* (settings › call recording), enter the Teams numbers (e.g. the number of an order desk), then "Übernehmen" (apply)
2. Inbound: callers hear the announcement before it rings (early media). Outbound: the called party hears it after answering
3. Recording starts when the call is answered, in stereo (left the A leg, right the other party), as WAV
4. The web interface uploads every finished recording and then deletes it locally. If the upload fails, it retries every 30 seconds; after `RECORDING_LOCAL_DAYS` (default 7) the recording is deleted even without a successful upload

**Interface to the recording system**

`POST` to `RECORDING_UPLOAD_URL` (HTTPS only), `Content-Type: multipart/form-data`, optionally with `Authorization: <RECORDING_UPLOAD_AUTH>`:

| Part | Content |
|---|---|
| `metadata` | JSON: `file`, `uuid`, `node`, `size`, `sha256` and `call` (start, answer, end, duration, direction, from, to, result, codec, SIP Call-ID from the call history) |
| `audio` | The recording (`audio/wav`) |

Any response with status 2xx counts as accepted. Most recording or storage systems can accept this through a small webhook (e.g. Azure Function, Power Automate with an HTTP trigger or your own service that stores the file in SharePoint or an archive).

**Announcement:** "Das nachfolgende Gespräch wird aus Qualitätsgründen aufgezeichnet." (The following call is recorded for quality purposes.) Under settings › call recording › "Stimme der Ansage" (voice) you can choose:

- **Männliche Stimme** (male, default) or **Weibliche Stimme** (female): included under `conf/sounds/`, synthetic German voices from [Piper](https://github.com/rhasspy/piper) with CC0 voice data
- **Eigene Datei** (your own file): upload directly in the web interface (WAV, MP3, M4A/AAC, OGG or FLAC, at most 10 MB and 30 seconds). The file is converted to WAV (mono, 16 kHz) automatically, silence at start and end is trimmed and the volume is normalised. With two SBCs the primary node copies it to the secondary node.

Every option can be played in the settings. The choice takes effect after "Übernehmen" (apply).

**Recording by key combination:** under "Aufzeichnung per Tastenkombination" choose a digit (e.g. 8). Teams users can then press `*8` on the Teams dial pad during a call: both sides hear the announcement, then the call is recorded until it ends. This applies to all calls through the SBC, not only to the numbers to be recorded. A second `*8` changes nothing. There is no key to stop the recording.

**Who may record by key?** Under "Tastenkombination erlaubt für" enter the object ID of an Entra group (e.g. "SBC Recording"). Every 10 minutes the web interface reads the members and their Teams numbers through Microsoft Graph; the SBC reacts to the key only in calls of these numbers. Without a group, everyone may. Required application permissions of the app registration (with admin consent, sign-in still with a certificate): `GroupMember.Read.All`, `TeamsTelephoneNumber.Read.All`.

**Storage in SharePoint:** instead of a webhook, the SBC can put the recordings directly into a SharePoint library:

1. Run `scripts/sharepoint-setup.ps1` (PowerShell 7, PnP.PowerShell). It creates the site (default `/sites/app-callrecording`) and the library "Aufzeichnungen" (recordings) with columns, restricts the library to the site owners and gives the SBC's app full control of exactly this site (`Sites.Selected`).
2. Add the application permissions `Sites.Selected`, `TeamsTelephoneNumber.Read.All` and `User.Read.All` to the app registration and grant consent.
3. In the web interface, set "Ablage in SharePoint" (storage in SharePoint) to the site address.

If the PnP app lacks the Graph permission `Sites.FullControl.All`, step 1 stops at the app permission with "Access denied". Then grant the access with Microsoft Graph PowerShell and run the script again with `-SkipAppPermission`:

```powershell
Connect-MgGraph -Scopes Sites.FullControl.All
$site = Invoke-MgGraphRequest GET "v1.0/sites/contoso.sharepoint.com:/sites/app-callrecording"
$perm = Invoke-MgGraphRequest POST "v1.0/sites/$($site.id)/permissions" -Body (@{
  roles = @('write'); grantedToIdentities = @(@{ application = @{ id = '<CLIENT-ID-OF-THE-SBC>'; displayName = 'Teams SBC' } }) } | ConvertTo-Json -Depth 5)
Invoke-MgGraphRequest PATCH "v1.0/sites/$($site.id)/permissions/$($perm.id)" -Body (@{ roles = @('fullcontrol') } | ConvertTo-Json)
```

Every recording ends up under `Aufzeichnungen/YYYY/MM/` with start, direction, numbers, duration and Teams user. The Teams user involved gets read access to their recordings (without an invitation email); site owners see all of them. A retention policy on the site controls when they are deleted. The SharePoint app [spfx-callrecording](https://github.com/mozilla0/spfx-callrecording) shows them in Teams.

**Listening:** in the call history, the details of a recorded call show a player as long as the recording is still on the SBC (i.e. until the upload, at most `RECORDING_LOCAL_DAYS`). Only `SBC.Admin` can listen to recordings; every access is logged with user and call UUID.

The overview shows admins the status (upload target, recordings not yet transferred, last error); recorded calls are marked in the history. The SBC does not capture Teams-internal calls or calls of other numbers. Certified compliance recording solutions are intended for comprehensive recording in Teams.

## High availability with two SBCs

Two SBCs at different locations (e.g. two VPS at different providers) keep telephony running even if one server fails. Teams distributes the calls across both itself and fails over if one does not answer.

```
                 ┌──────────── Microsoft Teams ────────────┐
                 │   voice route: sbc1 + sbc2 (failover)    │
                 └───────┬──────────────────────────┬───────┘
                   TLS   │                          │   TLS
                 ┌───────┴──────┐   node API   ┌────┴──────────┐
                 │ sbc1 primary │◄────────────►│ sbc2 secondary│
                 │ web interface│  AES-256-GCM │               │
                 └───────┬──────┘              └────┬──────────┘
                         └──── SIP provider ────────┘
```

**What the primary node takes care of**

- "Knoten" (nodes) overview: reachability, version, calls, Teams gateways and provider registration of both SBCs
- Settings are copied to the secondary node when saved. If they differ (e.g. because it was unreachable), the overview shows a notice with "Jetzt abgleichen" (sync now). On the secondary node the settings are read-only
- "Übernehmen" (apply): with "sobald kein Gespräch läuft" (once no call is running) both wait; with "sofort" (immediately) the secondary node restarts first, then – as soon as it is ready again – the primary node. So one node always accepts calls
- Calls and history of both nodes in one list (column "Knoten"), calls can be ended on both

If the primary node fails, the secondary node keeps switching calls; its own web interface then shows its status (settings only again through the primary node).

**Node interface**

- Separate port (`CLUSTER_BIND`, e.g. `8089`), reachable only from the other node: `scripts/firewall.sh` blocks everything except `CLUSTER_PEER_IP`; configure the hosting provider's cloud firewall accordingly
- Every message is encrypted and authenticated with AES-256-GCM (key from `CLUSTER_KEY`), with a timestamp (±60 s) and a nonce against replay. This protects the provider password even without a VPN; a private network (e.g. WireGuard) is still recommended
- The clocks of both servers must be synchronised via NTP

**Setup**

1. Second server with its own FQDN (e.g. `sbc2.example.com`), its own SIP/TLS certificate and its own installation (`deploy/install.sh`)
2. Primary node (`.env`): `CLUSTER_ROLE=primary`, `CLUSTER_NAME=sbc1`, `CLUSTER_PEER_URL=http://<IP sbc2>:8089`, `CLUSTER_PEER_IP=<IP sbc2>`. `install.sh` creates `CLUSTER_KEY`
3. Secondary node (`.env`): `CLUSTER_ROLE=secondary`, `CLUSTER_NAME=sbc2`, `CLUSTER_BIND=<IP sbc2>:8089`, `CLUSTER_PEER_IP=<IP sbc1>`, `CLUSTER_KEY` from the primary node (enter it directly on the server, not via chat or email)
4. On both: `sudo scripts/firewall.sh` and `docker compose up -d`
5. Entra ID: add the secondary node with its own address to the same app registration (additional redirect URIs, also upload its certificate `secrets/cert.pem`)
6. Teams: add both SBCs to the voice route:

```powershell
./scripts/teams-setup.ps1 -SbcFqdn sbc1.example.com,sbc2.example.com
```

**Provider:** each node registers itself. Either the provider allows several registrations on the same account, or the second node gets its own SIP account with the same numbers as a fallback target. That is why credentials are not copied by default (`CLUSTER_NO_SYNC`) and are set on the secondary node in its own `.env`.

Limits (concurrent calls) and call history apply per node.

## Protection against abuse

The most expensive case is a hijacked Teams account calling abroad. The SBC limits the damage in several stages (values in the web interface under *Einstellungen › Schutz vor Missbrauch*):

| Protection | Effect |
|---|---|
| Network | Teams only via TLS from the Microsoft networks, provider only from `PROVIDER_ALLOWED_CIDRS`, port 5060 closed, Event Socket local only |
| No relay | Calls from the provider only go to Teams; transfers (REFER) only to `*.pstnhub.microsoft.com`; no registrations on the SBC |
| Countries | Only destinations in `ALLOWED_COUNTRY_CODES`, everything else is rejected with 403 |
| Prefixes | `BLOCKED_PREFIXES` (satellite, special services, your own ranges such as `0848`) and premium-rate numbers are always blocked |
| Concurrent calls | Per caller `MAX_CALLS_PER_USER`, in total `MAX_OUTBOUND_CALLS` – further calls get "busy" |
| Duration | Outbound calls end after `MAX_CALL_MINUTES` |
| Warning | More than `FRAUD_ALERT_PER_HOUR` international calls or more than `ABUSE_ALERT_PER_HOUR` rejected calls per hour: red notice in the overview, log entry, optionally an e-mail |
| Media | `RTP_AUTO_ADJUST=safe` (provider side; Teams is protected by ICE and SRTP): voice packets only from the address in the SDP, other sources are discarded (RTP bleed/inject, CVE-2026-119293) |

Emergency and short numbers (112, 117, 118, 144 …) are exempt from limits and maximum duration.

Rejected calls appear in the history with their reason ("Blocked: country", "Blocked: user limit", "Unknown destination" …) and can be listed with the filter "Blocked".

### Warnings by e-mail

1. Allow the app in Exchange Online to send only from the sender mailbox (RBAC for applications):

   ```powershell
   Connect-ExchangeOnline
   New-ServicePrincipal -AppId <client-id> -ObjectId <object-id-of-the-enterprise-app> -DisplayName "SBC"
   New-DistributionGroup -Name "SBC senders" -Type Security -Members sbc@company.ch   # or an existing group
   New-ManagementScope -Name "SBC senders" -RecipientRestrictionFilter "MemberOfGroup -eq '<DN of the group>'"
   New-ManagementRoleAssignment -App <client-id> -Role "Application Mail.Send" -CustomResourceScope "SBC senders"
   ```

   The Graph permission `Mail.Send` in the app registration is not needed for this; it would apply to every mailbox in the tenant and should not be added.
2. In the web interface under *Protection against abuse*, enter "Sender of the warnings" (e.g. a shared mailbox `sbc@company.ch`) and "Send warnings by e-mail to".

"Send test e-mail" below "Sender of the warnings" checks the setup right away. An e-mail is sent when a warning starts, then at most one per hour while it lasts.

### Closing security holes quickly

Attacks on known holes in phone systems now arrive within hours of publication. Therefore:

- The GitHub Action rebuilds the images every Monday without cache (Debian security updates) and checks daily whether a new FreeSWITCH version has been released; if so, it opens an issue.
- `deploy/ops.sh audit` compares the running FreeSWITCH version and the images with the latest ones and checks provider networks, RTP protection, country restriction, firewall, SSH and event socket. It shows no values from the .env, only whether something is missing. `deploy/ops.sh status` shows its warnings.
- Apply critical updates within 24 hours with `deploy/ops.sh update`.

Also recommended:

- **Teams:** two voice routes, one for Switzerland (`^\+41`) in the PSTN usage of all users, one for international calls only for users who need it
- **Entra ID:** MFA via Conditional Access for all accounts with Teams Phone
- **Provider:** cost limit and blocking of expensive destinations in the customer portal, if offered

## Setting up Teams

With PowerShell 7 and the `MicrosoftTeams` module:

```powershell
Install-Module MicrosoftTeams -Scope CurrentUser

# create gateway, PSTN usage, voice route and voice routing policy
./scripts/teams-setup.ps1 -SbcFqdn sbc.example.com

# additionally a dial plan for Switzerland and enable a user
./scripts/teams-setup.ps1 -SbcFqdn sbc.example.com -CreateDialPlan `
  -UserUpn anna@example.com -PhoneNumber +41441234567
```

The script can be run several times and updates existing objects. Whether the SBC is connected shows after a few minutes in the Teams admin center under *Voice › Direct Routing* (SIP options status "Active") or in the web interface at the gateways `msteams1`–`msteams3`.

### Licences

| Account | Licence |
|---|---|
| Users with or without their own number who receive or make external calls | Microsoft 365 (e.g. Business Basic) + **Teams Phone Standard** |
| Resource account of an auto attendant or call queue | **Teams Phone Resource Account** (free) |

A Calling Plan is not needed; the connection to the public network runs through the SBC. Direct Routing has no registration with Microsoft: the web interface therefore shows "ohne Registrierung" (without registration) for `msteams1`–`msteams3`; what matters is "erreichbar" (reachable).

### Users without their own number

Users who only take calls from an auto attendant or a queue still need Teams Phone Standard and Enterprise Voice:

```powershell
Set-CsPhoneNumberAssignment -Identity colleague@example.com -EnterpriseVoiceEnabled $true
```

### Auto attendant with its own number

```powershell
$aaAppId = "ce933385-9390-45d1-9512-c8d228074e07"   # app ID "Auto attendant"
$ra = New-CsOnlineApplicationInstance -UserPrincipalName reception@example.com -ApplicationId $aaAppId -DisplayName "Reception"
Sync-CsOnlineApplicationInstance -ObjectId $ra.ObjectId -ApplicationId $aaAppId

# wait a few minutes until the account is visible in Entra ID, then assign the licence
Connect-MgGraph -Scopes "User.ReadWrite.All","Organization.Read.All"
Update-MgUser -UserId reception@example.com -UsageLocation CH
$sku = Get-MgSubscribedSku | Where-Object SkuPartNumber -eq "PHONESYSTEM_VIRTUALUSER"
Set-MgUserLicense -UserId reception@example.com -AddLicenses @(@{SkuId = $sku.SkuId}) -RemoveLicenses @()

# after 5–10 minutes number and policy
Set-CsPhoneNumberAssignment -Identity reception@example.com -PhoneNumber +41441234560 -PhoneNumberType DirectRouting
Grant-CsOnlineVoiceRoutingPolicy -Identity reception@example.com -PolicyName sip-trunk

# auto attendant that forwards all calls to one user
$target = New-CsAutoAttendantCallableEntity -Identity (Get-CsOnlineUser anna@example.com).Identity -Type User
$option = New-CsAutoAttendantMenuOption -Action TransferCallToTarget -DtmfResponse Automatic -CallTarget $target
$flow   = New-CsAutoAttendantCallFlow -Name "Default" -Menu (New-CsAutoAttendantMenu -Name "Default" -MenuOptions @($option))
$aa     = New-CsAutoAttendant -Name "Reception" -LanguageId "en-GB" -TimeZoneId "W. Europe Standard Time" -DefaultCallFlow $flow
New-CsOnlineApplicationInstanceAssociation -Identities @($ra.ObjectId) -ConfigurationId $aa.Identity -ConfigurationType AutoAttendant
```

Greeting, opening hours and menu can then be adjusted in the Teams admin center under *Voice › Auto attendants*. For a queue with an attendant console in Teams, see [spfx-teams-attendant](https://github.com/mozilla0/spfx-teams-attendant).

## Operations

```bash
deploy/ops.sh status      # containers, health, gateways, certificates, warnings of the security check
deploy/ops.sh audit       # security check (versions, networks, RTP protection, firewall, SSH)
deploy/ops.sh update      # backup, new images + git pull, restart; automatic rollback on failure
deploy/ops.sh rollback    # back to the state before the last update
deploy/ops.sh backup      # .env, secrets/, conf/ and web interface settings (last 10 in backups/)
deploy/ops.sh log gui     # logs, following (freeswitch or gui)
deploy/ops.sh logs 100    # last lines of both services without colours (for scripts)
```

The containers run with `read_only`, `no-new-privileges` and without Linux capabilities (FreeSWITCH only with the few it needs to start). The web interface runs in a distroless image as user 10001. The GitHub Action checks every push (fmt, clippy, tests, shellcheck, XML) and publishes the images to `ghcr.io/mozilla0/freeswitch-teams` and `ghcr.io/mozilla0/freeswitch-teams-gui` (tags `latest`, version, `sha-…`).

```bash
# console
docker exec -it freeswitch-teams fs_cli

# status
docker exec freeswitch-teams fs_cli -x "sofia status"
docker exec freeswitch-teams fs_cli -x "sofia status gateway provider"
docker exec freeswitch-teams fs_cli -x "sofia status gateway msteams1"
docker exec freeswitch-teams fs_cli -x "show calls"

# turn SIP trace on / off
docker exec freeswitch-teams fs_cli -x "sofia global siptrace on"
docker exec freeswitch-teams fs_cli -x "sofia global siptrace off"

# reload the dial plan after changes (without restart)
docker exec freeswitch-teams fs_cli -x "reloadxml"

# update to new versions (build arguments in the Dockerfile)
docker compose build --pull && docker compose up -d
```

Call flow overview:

| Direction | Context | Flow |
|---|---|---|
| Provider → Teams | `from-provider` | number and caller to E.164, bridge to `msteams1` → `msteams2` → `msteams3` |
| Teams → Provider | `from-teams` | block premium-rate numbers, number and caller in `PROVIDER_NUMBER_FORMAT`, bridge to `provider` |
| Transfer from Teams | `refer` | new call to the Refer-To URI at Microsoft, Referred-By is sent along |

FreeSWITCH is built with a small patch (`docker/patches/`): when Teams transfers a call to a Teams user, the Refer-To URI has no user part. Unpatched FreeSWITCH confirms such a REFER with 202 but never carries it out.

## Troubleshooting

| Problem | Cause / solution |
|---|---|
| SBC inactive in Teams, no OPTIONS | Firewall on 5061, FQDN not in the certificate, chain incomplete. Search the log for `TLS` |
| Microsoft does not answer OPTIONS | The Contact header contains an IP instead of the FQDN, or the domain is not verified in the tenant. Check with a SIP trace |
| `tls_verify` fails | Check the time on the host (NTP). To narrow it down, briefly set `TLS_VERIFY_POLICY=none` |
| Provider gateway `FAIL_WAIT` | Credentials, `PROVIDER_REALM`/`PROVIDER_PROXY`, outbound connection to the provider |
| Inbound calls do not arrive | `PROVIDER_ALLOWED_CIDRS` too narrow, destination number in an unknown format (log: "Unbekannte Zielnummer") |
| No audio | RTP ports in the firewall, wrong `PUBLIC_IP`, NAT without 1:1 forwarding |
| One-way audio | Under "Gespräche" (calls), the "Ton" (audio) column shows from which side nothing arrives ("kein Ton von Teams" or "kein Ton vom Provider"); the history keeps this. If nothing arrives from one side, usually a firewall (host, hosting provider or provider) blocks UDP 40000–40999 from that side, or the other side sends audio to a wrong address (check `PUBLIC_IP`) |
| Teams shows the caller without +41 | The provider sends the national number as display name. Since 0.10.0 the SBC replaces a display name made only of digits with the number in +41… format |
| Caller ID rejected by the provider | Adjust `PROVIDER_NUMBER_FORMAT` or `PROVIDER_CALLER_ID_IN_FROM`; the number must belong to the trunk |
| Transfer fails | Search the log for "Weiterleitung"; check target and x-m/x-t parameters with a SIP trace. Transfer to a Teams user with silence and then error 481: update to 0.14.1 or later |
| Web interface: "Anmeldung ohne MFA ist nicht erlaubt (Methoden: pwd)" (sign-in without MFA not allowed) | Entra ID did not require MFA for this sign-in (e.g. security defaults with a remembered session). Set up a Conditional Access policy: target resource = the SBC's app, grant = "Require multifactor authentication" or an authentication strength. Then sign in again |
| Web interface: "hat keine Rolle" (has no role) | Assign the user/group to the app role `SBC.Admin` or `SBC.Reader` in Entra ID |
| Web interface: AADSTS700027 / invalid_client | Certificate not uploaded to the app registration (or a different one); compare the thumbprint with `deploy/ops.sh status` |
| Web interface: AADSTS50011 (redirect URI) | `GUI_PUBLIC_URL` does not match the redirect URI in the app registration |
| Web interface: back to the login after signing in | The page is not opened via `https://` (secure cookie) or `GUI_PUBLIC_URL` is wrong |
| Web interface: log stays empty | Reverse proxy buffers server-sent events |
| Web interface: `invalid_resource` (AADSTS500011) | The app registration lacks the application ID URI `api://<client-id>` or the scope `access` ("Expose an API") |
| Reverse proxy: "Gateway Timeout" | Proxy cannot reach `GUI_BIND`: check the bind address (`ss -lntp \| grep 8088`), with `ufw` allow the Docker networks |
| Reverse proxy: "404 page not found" | There is no HTTPS route for the name; with Pangolin turn on "Enable TLS" for the resource |
| FreeSWITCH container keeps restarting | Log: "Zertifikat nicht lesbar" (certificate not readable) – SIP/TLS certificate missing or wrong paths in the `.env` (section "Certificate") |
| Log: "Warte auf Netz" (waiting for network) or "Netz … nicht bereit" (network not ready) | The server has no default route yet, or DNS does not resolve `sip.pstnhub.microsoft.com` or `SBC_FQDN`. The container keeps retrying; if it persists, check network and DNS on the host. Waiting time: `NETWORK_WAIT_SECONDS` |
| Gateway `provider` registered, call counter stays 0 | INVITE does not arrive: check port `PROVIDER_SIP_PORT` in the cloud firewall, `ufw` and `PROVIDER_ALLOWED_CIDRS` |
| `Grant-CsOnlineVoiceRoutingPolicy`: "not found" | `teams-setup.ps1` has not been run yet |

## Tested

| Area | Status |
|---|---|
| Provider | Swiss SIP trunk with registration over UDP, numbers in E.164 format |
| Teams | Direct Routing, SIP OPTIONS to all three Microsoft proxies, calls provider → Teams and Teams → provider with SRTP, auto attendant with resource account, transfers by a calling bot to Teams users |
| SIP/TLS certificate | Let's Encrypt, taken from Traefik (Pangolin) with `tls-from-traefik.sh` |
| Web interface | Sign-in via Entra ID with MFA, admin and reader roles, running behind Pangolin |
| Operations | Debian on a VPS with ufw and cloud firewall, images from ghcr.io |

## Known limitations

- Not a certified SBC (see above)
- No media bypass, no Local Media Optimization
- Consultative transfer through the SBC is untested
- Emergency calls: the location for emergency calls is the address registered with the provider
- Number normalisation is designed for Swiss numbers (9 digits after the `0`). For other countries adapt `conf/dialplan/sbc.xml`
- One provider trunk per installation

## Repository layout

```
docker/
  Dockerfile          FreeSWITCH from source (sofia-sip, spandsp, FreeSWITCH)
  patches/            small fixes to FreeSWITCH, applied at build time
  modules.conf        modules built
  entrypoint.sh       start in the container
  fs-prepare.sh       generates configuration from .env and the web interface, prepares TLS
  reload-tls.sh       certificate change without dropping calls
  healthcheck.sh      Docker health check
  wait-network.sh     waits for network and DNS at startup
conf/
  freeswitch.xml, vars.xml
  autoload_configs/   modules, core, ACLs, logging, Event Socket
  sip_profiles/       teams.xml, provider.xml
  dialplan/sbc.xml    call routing
  templates/          templates for the generated parts
gui/
  Dockerfile          web interface (Rust, distroless)
  src/                server: Event Socket, API, Entra ID sign-in, settings, version
  web/                interface (HTML, CSS, JavaScript, logo, Sora font)
deploy/
  install.sh          initial installation (interactive)
  ops.sh              status | update | rollback | backup | log
scripts/
  firewall.sh               nftables rules
  certbot-deploy-hook.sh    hook for certificate renewal (SIP/TLS)
  tls-from-traefik.sh       take the SIP/TLS certificate from Traefik's acme.json
  gui-cert.sh               create the web interface's certificate for Entra ID
  entra-app.ps1             app registration in Entra ID
  teams-setup.ps1           Teams configuration with PowerShell
  sharepoint-setup.ps1      SharePoint site and library for recordings
sounds/                     your own announcements and hold music (see sounds/README.en.md)
assets/                     logo (SVG) and Entra app logo (PNG 215×215)
CHANGELOG.md                changes; top version = app version
```

## License

FreeSWITCH is licensed under the MPL 1.1, the Sora font under the SIL Open Font License 1.1 (`gui/web/fonts/OFL.txt`). Configuration, scripts and web interface in this repo are licensed under the **GNU Affero General Public License v3.0** (`LICENSE`, SPDX `AGPL-3.0-only`). Anyone who modifies the SBC and makes it available to others over a network (e.g. as a hosted service) must also make the modified source code available to those users.
