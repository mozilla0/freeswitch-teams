#!/usr/bin/env bash
# Übernimmt das Zertifikat für SBC_FQDN aus der acme.json eines Traefik-Reverse-Proxys
# (z. B. Pangolin), wenn Port 80 schon belegt ist und keine DNS-Challenge möglich ist.
#
# Voraussetzung: Im Reverse Proxy existiert eine HTTPS-Ressource für SBC_FQDN, damit
# Traefik das Zertifikat bei Let's Encrypt holt und selbst erneuert. Die Ressource darf
# den Zugriff komplett sperren – das Zertifikat wird trotzdem ausgestellt.
#
# Aufruf (als root, im Repo-Verzeichnis):
#   scripts/tls-from-traefik.sh             Zertifikat übernehmen, bei Änderung FreeSWITCH neu laden
#   scripts/tls-from-traefik.sh --install   zusätzlich systemd-Timer einrichten (täglich)
#
# Umgebung (optional):
#   ACME_JSON   Pfad zur acme.json (Standard: wird an üblichen Orten gesucht)
#   OUT_DIR     Zielverzeichnis (Standard: /etc/freeswitch-teams/tls)
set -euo pipefail

cd "$(dirname "$0")/.."
REPO_DIR="$(pwd)"
ENV_FILE="$REPO_DIR/.env"
OUT_DIR="${OUT_DIR:-/etc/freeswitch-teams/tls}"
CONTAINER="${FREESWITCH_CONTAINER:-freeswitch-teams}"

fail() { echo "FEHLER: $*" >&2; exit 1; }
get_env() { grep -E "^$1=" "$ENV_FILE" 2>/dev/null | tail -1 | cut -d= -f2- || true; }
set_env() {
  if grep -qE "^$1=" "$ENV_FILE"; then sed -i "s|^$1=.*|$1=$2|" "$ENV_FILE"; else echo "$1=$2" >> "$ENV_FILE"; fi
}

[ "$(id -u)" -eq 0 ] || fail "Bitte als root ausführen."
[ -f "$ENV_FILE" ] || fail ".env nicht gefunden ($ENV_FILE)"
command -v jq >/dev/null || fail "jq fehlt (apt install jq)"
command -v openssl >/dev/null || fail "openssl fehlt"

FQDN="$(get_env SBC_FQDN)"
[ -n "$FQDN" ] || fail "SBC_FQDN ist in der .env nicht gesetzt"

if [ "${1:-}" = "--install" ]; then
  cat > /etc/systemd/system/freeswitch-teams-tls.service <<EOF
[Unit]
Description=SIP/TLS-Zertifikat für den Teams-SBC aus Traefik übernehmen

[Service]
Type=oneshot
ExecStart=$REPO_DIR/scripts/tls-from-traefik.sh
EOF
  cat > /etc/systemd/system/freeswitch-teams-tls.timer <<'EOF'
[Unit]
Description=Täglich das SIP/TLS-Zertifikat für den Teams-SBC prüfen

[Timer]
OnCalendar=*-*-* 03:17:00
RandomizedDelaySec=15m
Persistent=true

[Install]
WantedBy=timers.target
EOF
  systemctl daemon-reload
  systemctl enable --now freeswitch-teams-tls.timer
  echo "Timer freeswitch-teams-tls.timer eingerichtet."
fi

# acme.json suchen
if [ -z "${ACME_JSON:-}" ]; then
  for p in /opt/pangolin/config/letsencrypt/acme.json /root/pangolin/config/letsencrypt/acme.json \
           /srv/pangolin/config/letsencrypt/acme.json /opt/traefik/acme.json /etc/traefik/acme.json; do
    if [ -f "$p" ]; then ACME_JSON="$p"; break; fi
  done
fi
[ -n "${ACME_JSON:-}" ] && [ -f "$ACME_JSON" ] || \
  fail "acme.json nicht gefunden. Pfad suchen mit: find / -name acme.json 2>/dev/null – dann ACME_JSON=<Pfad> setzen"

# Eintrag für den FQDN (oder ein passendes Wildcard-Zertifikat) holen
WILD="*.${FQDN#*.}"
pick() {
  jq -r --arg d "$1" --arg f "$2" '
    [ .[]? | (.Certificates // [])[]
      | select(.domain.main == $d or ((.domain.sans // []) | index($d))) ][0] // empty | .[$f]
  ' "$ACME_JSON"
}
CERT_B64="$(pick "$FQDN" certificate)"; KEY_B64="$(pick "$FQDN" key)"
if [ -z "$CERT_B64" ]; then
  CERT_B64="$(pick "$WILD" certificate)"; KEY_B64="$(pick "$WILD" key)"
fi
[ -n "$CERT_B64" ] && [ -n "$KEY_B64" ] || \
  fail "Kein Zertifikat für $FQDN in $ACME_JSON. Im Reverse Proxy eine HTTPS-Ressource für $FQDN anlegen und kurz warten."

tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
echo "$CERT_B64" | base64 -d > "$tmp/fullchain.pem"
echo "$KEY_B64" | base64 -d > "$tmp/privkey.pem"

# Prüfen: gültig, passt zum Schlüssel, deckt den FQDN ab
openssl x509 -in "$tmp/fullchain.pem" -noout -checkend 0 >/dev/null || fail "Zertifikat in acme.json ist abgelaufen"
cert_pub="$(openssl x509 -in "$tmp/fullchain.pem" -noout -pubkey | openssl sha256)"
key_pub="$(openssl pkey -in "$tmp/privkey.pem" -pubout | openssl sha256)"
[ "$cert_pub" = "$key_pub" ] || fail "Zertifikat und Schlüssel passen nicht zusammen"

install -d -m 0700 "$OUT_DIR"
changed=0
if ! cmp -s "$tmp/fullchain.pem" "$OUT_DIR/fullchain.pem" 2>/dev/null || \
   ! cmp -s "$tmp/privkey.pem" "$OUT_DIR/privkey.pem" 2>/dev/null; then
  install -m 0644 "$tmp/fullchain.pem" "$OUT_DIR/fullchain.pem"
  install -m 0600 "$tmp/privkey.pem" "$OUT_DIR/privkey.pem"
  changed=1
fi

# .env auf das Zielverzeichnis zeigen lassen
env_changed=0
if [ "$(get_env TLS_FULLCHAIN)" != "$OUT_DIR/fullchain.pem" ]; then
  set_env TLS_HOST_DIR "$OUT_DIR"
  set_env TLS_FULLCHAIN "$OUT_DIR/fullchain.pem"
  set_env TLS_PRIVKEY "$OUT_DIR/privkey.pem"
  env_changed=1
fi

echo "Zertifikat für $FQDN: $(openssl x509 -in "$OUT_DIR/fullchain.pem" -noout -enddate | cut -d= -f2)"

if [ "$env_changed" -eq 1 ]; then
  echo ".env angepasst (TLS_HOST_DIR, TLS_FULLCHAIN, TLS_PRIVKEY) – Container wird neu erstellt."
  docker compose up -d freeswitch
elif [ "$changed" -eq 1 ]; then
  if docker ps --format '{{.Names}}' | grep -qx "$CONTAINER"; then
    docker exec -d "$CONTAINER" /usr/local/bin/reload-tls.sh
    echo "Neues Zertifikat – Wechsel in $CONTAINER angestossen."
  fi
else
  echo "Unverändert."
fi
