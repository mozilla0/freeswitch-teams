#!/usr/bin/env bash
# Betrieb des Teams-SBC: status | update | rollback | backup | log [dienst]
#
#   status    Container, Health, Gateways, Zertifikate
#   update    Sicherung, neue Images (und git pull), Neustart; bei Fehler automatisch zurück
#   rollback  Zurück auf die Images (und Konfiguration) vor dem letzten Update
#   backup    .env, secrets/, conf/ und Einstellungen der Weboberfläche sichern
#   log       Logs anzeigen (freeswitch oder gui)
set -euo pipefail
# Bei einem Fehler nicht stillschweigend abbrechen, sondern Zeile und Befehl nennen
trap 'echo "FEHLER in deploy/ops.sh Zeile $LINENO: $BASH_COMMAND" >&2' ERR

cd "$(dirname "$0")/.."
OPS_DIR=.ops
BACKUP_DIR=backups
SERVICES=(freeswitch gui)
mkdir -p "$OPS_DIR" "$BACKUP_DIR"

get_env() { sed -n "s/^$1=//p" .env 2>/dev/null | tail -n1; }

# Image eines Dienstes laut docker-compose.yml (ohne Abbruch, falls docker compose
# die Abfrage nicht kennt; dann aus dem laufenden Container)
image_of() {
  local img id
  img="$(docker compose config --images "$1" 2>/dev/null | sed -n 1p || true)"
  if [ -z "$img" ]; then
    id="$(docker compose ps -q "$1" 2>/dev/null || true)"
    [ -n "$id" ] && img="$(docker inspect -f '{{.Config.Image}}' "$id" 2>/dev/null || true)"
  fi
  printf '%s' "$img"
}

check_no_secret() {
  if grep -Eq '^(ENTRA_CLIENT_SECRET|CLIENT_SECRET|GUI_CLIENT_SECRET|GUI_OIDC_SECRET)=.+' .env; then
    echo "FEHLER: In der .env ist ein Client-Secret konfiguriert. Erst auf Zertifikat umstellen (README «Von Client-Geheimnis auf Zertifikat»)." >&2
    exit 1
  fi
}

cert_line() { # cert_line Datei Bezeichnung
  local f="$1" label="$2" end days fp
  if [ ! -r "$f" ]; then echo "$label: nicht lesbar ($f)"; return; fi
  end="$(openssl x509 -in "$f" -noout -enddate | cut -d= -f2)"
  days=$(( ( $(date -d "$end" +%s) - $(date +%s) ) / 86400 ))
  fp="$(openssl x509 -in "$f" -noout -fingerprint -sha1 | cut -d= -f2 | tr -d ':')"
  echo "$label: gültig bis $(date -d "$end" +%d.%m.%Y) (noch $days Tage), SHA-1 $fp"
}

healthy() { # alle Dienste laufen und sind healthy
  local s state
  for s in "${SERVICES[@]}"; do
    state="$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$(docker compose ps -q "$s")" 2>/dev/null || echo fehlt)"
    [ "$state" = "healthy" ] || return 1
  done
}

wait_healthy() {
  local _
  for _ in $(seq 1 36); do
    if healthy; then return 0; fi
    sleep 5
  done
  return 1
}

cmd_status() {
  docker compose ps
  echo
  local bind
  bind="$(get_env GUI_BIND)"; bind="${bind:-127.0.0.1:8088}"
  echo "Weboberfläche: $(curl -fsS "http://$bind/healthz" 2>/dev/null || echo 'nicht erreichbar')"
  docker exec freeswitch-teams fs_cli -x 'sofia status' 2>/dev/null | grep -E 'profile|gateway' || echo "FreeSWITCH: nicht erreichbar"
  echo
  cert_line secrets/entra.pem "Zertifikat Entra ID"
  cert_line "$(get_env TLS_FULLCHAIN)" "Zertifikat SIP/TLS"
}

cmd_backup() {
  local ts file vol
  ts="$(date +%Y%m%d-%H%M%S)"
  file="$BACKUP_DIR/sbc-$ts.tar.gz"
  vol="$(docker volume ls -q --filter label=com.docker.compose.volume=sbc-shared | head -n1)"
  rm -rf "$OPS_DIR/backup-tmp" && mkdir -p "$OPS_DIR/backup-tmp/shared"
  if [ -n "$vol" ]; then
    docker run --rm -v "$vol:/data:ro" -v "$PWD/$OPS_DIR/backup-tmp/shared:/out" \
      --entrypoint /bin/sh "$(image_of freeswitch)" -c 'cp -a /data/. /out/' 2>/dev/null || true
  fi
  tar czf "$file" .env secrets conf docker-compose.yml -C "$OPS_DIR/backup-tmp" shared
  rm -rf "$OPS_DIR/backup-tmp"
  chmod 600 "$file"
  echo "Sicherung: $file"
  # Nur die letzten 10 Sicherungen behalten
  find "$BACKUP_DIR" -maxdepth 1 -name 'sbc-*.tar.gz' -printf '%T@ %p\n' | sort -rn | tail -n +11 | cut -d' ' -f2- | xargs -r rm -f || true
}

save_rollback_point() {
  local s img id
  for s in "${SERVICES[@]}"; do
    img="$(image_of "$s")"
    id="$(docker inspect -f '{{.Image}}' "$(docker compose ps -q "$s")" 2>/dev/null || true)"
    if [ -n "$id" ] && [ -n "$img" ]; then
      docker tag "$id" "${img%:*}:rollback"
      echo "$s ${img%:*}:rollback" >> "$OPS_DIR/rollback.new"
    fi
  done
  if [ -f "$OPS_DIR/rollback.new" ]; then mv "$OPS_DIR/rollback.new" "$OPS_DIR/rollback"; fi
  if [ -d .git ]; then git rev-parse HEAD > "$OPS_DIR/rollback-rev"; fi
}

cmd_rollback() {
  [ -f "$OPS_DIR/rollback" ] || { echo "Kein Rücksprungpunkt vorhanden." >&2; exit 1; }
  local s ref img
  while read -r s ref; do
    img="$(image_of "$s")"
    docker tag "$ref" "$img"
    echo "$s ← $ref"
  done < "$OPS_DIR/rollback"
  if [ -d .git ] && [ -f "$OPS_DIR/rollback-rev" ]; then
    git checkout "$(cat "$OPS_DIR/rollback-rev")" -- conf docker-compose.yml docker scripts deploy
    echo "Konfiguration auf $(cut -c1-7 "$OPS_DIR/rollback-rev") zurückgesetzt."
  fi
  docker compose up -d --no-build
  if wait_healthy; then echo "Rollback erfolgreich."; else echo "WARNUNG: Nach dem Rollback nicht alle Dienste healthy." >&2; exit 1; fi
}

cmd_update() {
  check_no_secret
  cmd_backup
  save_rollback_point
  if [ -d .git ]; then git pull --ff-only; fi
  check_no_secret
  docker compose pull
  docker compose up -d --no-build
  echo "Warte auf gesunde Dienste …"
  if wait_healthy; then
    echo "Update erfolgreich."
    cmd_status
  else
    echo "Update fehlgeschlagen – automatischer Rücksprung." >&2
    docker compose logs --tail 50 >&2 || true
    cmd_rollback
    exit 1
  fi
}

cmd_log() {
  docker compose logs -f --tail 200 "${1:-}"
}

case "${1:-}" in
  status) cmd_status ;;
  update) cmd_update ;;
  rollback) cmd_rollback ;;
  backup) cmd_backup ;;
  log) cmd_log "${2:-}" ;;
  *) echo "Aufruf: $0 status|update|rollback|backup|log [freeswitch|gui]" >&2; exit 2 ;;
esac
