#!/usr/bin/env bash
# Erstinstallation des Teams-SBC auf einem Linux-Server mit Docker.
# Interaktiv: legt .env an, erzeugt Passwörter und das Entra-Zertifikat,
# meldet sich bei ghcr.io an und startet die Container.
#
# Aufruf im Repo-Verzeichnis:  sudo deploy/install.sh
# Optionale Umgebungsvariablen: GHCR_PAT (Lesezugriff auf Packages), GH_PAT (git pull privater Repos)
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

info() { printf '\n\033[1m%s\033[0m\n' "$*"; }
fail() { printf 'FEHLER: %s\n' "$*" >&2; exit 1; }

ask() { # ask VAR "Frage" [Standard]
  local var="$1" q="$2" def="${3:-}" val
  if [ -n "$def" ]; then read -r -p "$q [$def]: " val; val="${val:-$def}"; else read -r -p "$q: " val; fi
  printf -v "$var" '%s' "$val"
}

ask_secret() { # ask_secret VAR "Frage"
  local var="$1" q="$2" val
  read -r -s -p "$q: " val; echo
  printf -v "$var" '%s' "$val"
}

# Wert in .env setzen (Zeile ersetzen oder anhängen), Sonderzeichen sicher
set_env() {
  local key="$1" val="$2" tmp
  tmp="$(mktemp)"
  awk -v k="$key" -v v="$val" 'BEGIN{done=0} $0 ~ "^"k"=" {print k"="v; done=1; next} {print} END{if(!done) print k"="v}' .env > "$tmp"
  cat "$tmp" > .env
  rm -f "$tmp"
}

get_env() { sed -n "s/^$1=//p" .env | tail -n1; }

command -v docker >/dev/null || fail "Docker ist nicht installiert"
docker compose version >/dev/null 2>&1 || fail "Docker Compose (Plugin) fehlt"
command -v openssl >/dev/null || fail "openssl fehlt"

v=""
info "1/5 Konfiguration (.env)"
if [ -f .env ]; then
  echo ".env existiert bereits – vorhandene Werte bleiben, fehlende werden ergänzt."
else
  cp .env.example .env
fi
chmod 600 .env

if [ -z "$(get_env SBC_FQDN)" ] || [ "$(get_env SBC_FQDN)" = "sbc.example.ch" ]; then
  ask SBC_FQDN "FQDN des SBC (Domain im M365-Tenant verifiziert)"
  set_env SBC_FQDN "$SBC_FQDN"
  set_env TLS_FULLCHAIN "/etc/letsencrypt/live/$SBC_FQDN/fullchain.pem"
  set_env TLS_PRIVKEY "/etc/letsencrypt/live/$SBC_FQDN/privkey.pem"
fi
if [ -z "$(get_env PROVIDER_PROXY)" ]; then
  ask v "SIP-Server des Providers (z. B. sip.example.net)"; set_env PROVIDER_PROXY "$v"
  ask v "Benutzername des SIP-Trunks"; set_env PROVIDER_USERNAME "$v"
  ask_secret v "Passwort des SIP-Trunks"; set_env PROVIDER_PASSWORD "$v"
  ask v "Netze des Providers (kommagetrennt, leer = alle)" ""; set_env PROVIDER_ALLOWED_CIDRS "$v"
fi
if [ "$(get_env ESL_PASSWORD)" = "bitte-aendern" ] || [ -z "$(get_env ESL_PASSWORD)" ]; then
  set_env ESL_PASSWORD "$(openssl rand -hex 24)"
  echo "ESL_PASSWORD erzeugt."
fi
if [ -z "$(get_env GUI_SESSION_SECRET)" ]; then
  set_env GUI_SESSION_SECRET "$(openssl rand -hex 32)"
  echo "GUI_SESSION_SECRET erzeugt."
fi
if [ -z "$(get_env GUI_PUBLIC_URL)" ] || [ "$(get_env GUI_PUBLIC_URL)" = "https://sbc-admin.example.ch" ]; then
  ask v "Öffentliche Adresse der Weboberfläche" "https://sbc-admin.$(get_env SBC_FQDN | cut -d. -f2-)"
  set_env GUI_PUBLIC_URL "$v"
fi
if [ -z "$(get_env ENTRA_TENANT_ID)" ]; then
  echo "Tenant- und Anwendungs-ID gibt scripts/entra-app.ps1 aus (kann auch später eingetragen werden)."
  ask v "ENTRA_TENANT_ID" ""; set_env ENTRA_TENANT_ID "$v"
  ask v "ENTRA_CLIENT_ID" ""; set_env ENTRA_CLIENT_ID "$v"
fi
if [ -n "$(get_env CLUSTER_ROLE)" ] && [ -z "$(get_env CLUSTER_KEY)" ]; then
  if [ "$(get_env CLUSTER_ROLE)" = "primary" ]; then
    set_env CLUSTER_KEY "$(openssl rand -hex 32)"
    echo "CLUSTER_KEY erzeugt – denselben Wert in der .env des Sekundärknotens eintragen (nicht per Chat oder E-Mail übertragen)."
  else
    fail "CLUSTER_KEY fehlt: Wert aus der .env des Primärknotens übernehmen."
  fi
fi
if grep -Eq '^(ENTRA_CLIENT_SECRET|CLIENT_SECRET|GUI_CLIENT_SECRET|GUI_OIDC_SECRET)=.+' .env; then
  fail "In der .env ist ein Client-Secret gesetzt. Die Anmeldung erfolgt nur mit Zertifikat – Zeile entfernen."
fi

info "2/5 Zertifikat für Entra ID"
if [ -f secrets/entra.pem ]; then
  echo "secrets/entra.pem vorhanden:"
  openssl x509 -in secrets/entra.pem -noout -subject -enddate
else
  scripts/gui-cert.sh
fi

info "3/5 Anmeldung bei ghcr.io"
if [ -n "${GHCR_PAT:-}" ]; then
  echo "$GHCR_PAT" | docker login ghcr.io -u mozilla0 --password-stdin
else
  echo "GHCR_PAT nicht gesetzt – überspringe (öffentliche Images oder bereits angemeldet)."
fi
if [ -n "${GH_PAT:-}" ] && [ -d .git ]; then
  git config credential.helper store
  printf 'https://mozilla0:%s@github.com\n' "$GH_PAT" > "$HOME/.git-credentials"
  chmod 600 "$HOME/.git-credentials"
  echo "Zugang für git pull gespeichert."
fi

info "4/5 Firewall"
read -r -p "nftables-Regeln jetzt anwenden (scripts/firewall.sh)? [j/N] " yn
if [ "${yn:-n}" = "j" ]; then scripts/firewall.sh; fi

if command -v ufw >/dev/null && ufw status 2>/dev/null | grep -q "Status: active"; then
  echo
  echo "Hinweis: ufw ist aktiv und blockt die SBC-Ports unabhängig von nftables. Freigaben (README «Firewall»):"
  echo "  ufw allow from 52.112.0.0/14 to any port $(get_env TEAMS_TLS_PORT) proto tcp"
  echo "  ufw allow from 52.120.0.0/14 to any port $(get_env TEAMS_TLS_PORT) proto tcp"
  for n in $(get_env PROVIDER_ALLOWED_CIDRS | tr ',' ' '); do
    echo "  ufw allow from $n to any port $(get_env PROVIDER_SIP_PORT)"
  done
  echo "  ufw allow $(get_env RTP_START_PORT):$(get_env RTP_END_PORT)/udp"
  if [ -n "$(get_env CLUSTER_BIND)" ]; then
    echo "  ufw allow from $(get_env CLUSTER_PEER_IP) to any port $(get_env CLUSTER_BIND | sed 's/.*://') proto tcp"
  fi
  case "$(get_env GUI_BIND)" in
    172.*) echo "  ufw allow from 172.16.0.0/12 to ${GUI_BIND_IP:-$(get_env GUI_BIND | cut -d: -f1)} port $(get_env GUI_BIND | cut -d: -f2) proto tcp" ;;
  esac
fi

info "5/5 Container starten"
docker compose pull
docker compose up -d
sleep 10
deploy/ops.sh status || true

cat <<TXT

Fertig. Noch offen:
  - Zertifikat für SIP/TLS bereitstellen (README «Zertifikat»), Pfade in der .env prüfen
  - secrets/cert.pem in der App-Registrierung hochladen (scripts/entra-app.ps1)
  - Reverse Proxy auf $(get_env GUI_BIND) einrichten, öffentlich: $(get_env GUI_PUBLIC_URL)
  - Teams einrichten: scripts/teams-setup.ps1
Verzeichnis: $ROOT
TXT
