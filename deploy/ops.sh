#!/usr/bin/env bash
# Betrieb des Teams-SBC: status | audit | update | rollback | backup | log [dienst] | logs [zeilen]
#
#   status    Container, Health, Gateways, Zertifikate, Kurzfassung der Sicherheitsprüfung
#   audit     Sicherheitsprüfung (zeigt keine Werte aus der .env, nur ob etwas fehlt)
#   update    Sicherung, neue Images (und git pull), Neustart; bei Fehler automatisch zurück
#   rollback  Zurück auf die Images (und Konfiguration) vor dem letzten Update
#   backup    .env, secrets/, conf/ und Einstellungen der Weboberfläche sichern
#   log       Logs anzeigen (freeswitch oder gui, fortlaufend)
#   logs      Letzte Zeilen beider Dienste, ohne Farben und ohne Nachfolgen (für Skripte)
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

# git als Besitzer des Repos ausführen (als root sonst «dubious ownership» und Dateien mit falschem Besitzer)
git_repo() {
  local owner
  owner="$(stat -c %U .)"
  if [ "$(id -u)" = 0 ] && [ "$owner" != root ]; then
    sudo -u "$owner" git "$@"
  else
    git "$@"
  fi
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

# Wirksamer Wert: Einstellung aus der Weboberfläche vor .env (wie fs-prepare.sh)
eff_env() {
  local v
  v="$(docker exec freeswitch-teams sh -c 'cat /var/lib/freeswitch-teams/settings.env 2>/dev/null' 2>/dev/null \
    | sed -n "s/^$1=//p" | tail -n1 | base64 -d 2>/dev/null || true)"
  if [ -n "$v" ]; then printf '%s' "$v"; else get_env "$1" | tr -d '"\r'; fi
}

# Digest eines Images in ghcr.io (öffentliche Images, anonymes Token)
remote_digest() { # remote_digest ghcr.io/owner/name:tag
  local ref="${1#ghcr.io/}" repo tag tok
  repo="${ref%:*}"; tag="${ref##*:}"
  tok="$(curl -fsS --max-time 10 "https://ghcr.io/token?scope=repository:$repo:pull" 2>/dev/null | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')"
  [ -n "$tok" ] || return 0
  curl -fsSI --max-time 10 -H "Authorization: Bearer $tok" \
    -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json' \
    "https://ghcr.io/v2/$repo/manifests/$tag" 2>/dev/null | tr -d '\r' | sed -n 's/^[Dd]ocker-[Cc]ontent-[Dd]igest: //p'
}

AUDIT_WARN=0
ok()   { echo "OK:      $*"; }
warn() { echo "WARNUNG: $*"; AUDIT_WARN=$((AUDIT_WARN + 1)); }
info() { echo "HINWEIS: $*"; }

cmd_audit() {
  local fs_ver latest img local_d remote_d s v port
  AUDIT_WARN=0
  echo "== Software =="
  fs_ver="$(docker exec freeswitch-teams fs_cli -x version 2>/dev/null | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -n1 || true)"
  # Neueste Version über die Weiterleitung von «releases/latest» (ohne API-Limit)
  latest="$(curl -fsSI --max-time 10 https://github.com/signalwire/freeswitch/releases/latest 2>/dev/null \
    | tr -d '\r' | sed -n 's#^[Ll]ocation: .*/tag/v\{0,1\}##p' | head -n1 || true)"
  if [ -z "$latest" ] && command -v git >/dev/null 2>&1; then
    latest="$(git ls-remote --tags --refs https://github.com/signalwire/freeswitch 'v1.*' 2>/dev/null \
      | sed 's#.*refs/tags/v##' | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n1 || true)"
  fi
  if [ -z "$fs_ver" ]; then
    warn "FreeSWITCH-Version nicht lesbar (läuft der Container?)"
  elif [ -z "$latest" ]; then
    info "FreeSWITCH $fs_ver, neueste Version nicht abrufbar"
  elif [ "$fs_ver" = "$latest" ]; then
    ok "FreeSWITCH $fs_ver ist die neueste Version"
  else
    warn "FreeSWITCH $fs_ver läuft, $latest ist erschienen – Repo-Update abwarten oder FREESWITCH_VERSION anheben"
  fi
  for s in "${SERVICES[@]}"; do
    img="$(image_of "$s")"
    [ -n "$img" ] || continue
    local_d="$(docker image inspect -f '{{range .RepoDigests}}{{println .}}{{end}}' "$img" 2>/dev/null | sed -n 's/.*@//p' | head -n1 || true)"
    remote_d="$(remote_digest "$img")"
    if [ -z "$remote_d" ] || [ -z "$local_d" ]; then
      info "Image $s: Vergleich mit der Registry nicht möglich"
    elif [ "$local_d" = "$remote_d" ]; then
      ok "Image $s ist aktuell"
    else
      warn "Image $s: neueres Image verfügbar (ops.sh update)"
    fi
  done

  echo; echo "== Zugriff =="
  if [ -n "$(eff_env PROVIDER_ALLOWED_CIDRS)" ]; then ok "Erlaubte Provider-Netze gesetzt"
  else warn "PROVIDER_ALLOWED_CIDRS leer – Provider-Port nimmt SIP von jeder Adresse an"; fi
  if [ -n "$(get_env PROVIDER_MEDIA_CIDRS)" ]; then ok "RTP auf Microsoft und Provider beschränkt (PROVIDER_MEDIA_CIDRS)"
  else info "PROVIDER_MEDIA_CIDRS leer – RTP-Bereich offen (FreeSWITCH nimmt nur Pakete laufender Gespräche an)"; fi
  v="$(eff_env RTP_AUTO_ADJUST)"; v="${v:-safe}"
  if [ "$v" = "on" ]; then warn "RTP_AUTO_ADJUST=on – Schutz vor RTP-Übernahme aus"; else ok "Schutz vor RTP-Übernahme: $v"; fi
  v="$(eff_env TLS_VERIFY_POLICY)"; v="${v:-out}"
  if [ "$v" = "none" ]; then warn "TLS_VERIFY_POLICY=none – Zertifikat von Microsoft wird nicht geprüft"; else ok "TLS-Prüfung Teams: $v"; fi
  if grep -q '^ALLOWED_COUNTRY_CODES=$' .env 2>/dev/null && [ -z "$(eff_env ALLOWED_COUNTRY_CODES)" ]; then
    warn "ALLOWED_COUNTRY_CODES leer – Anrufe in alle Länder erlaubt"
  else ok "Länderfreigabe aktiv"; fi
  v="$(eff_env ABUSE_ALERT_PER_HOUR)"
  if [ "${v:-5}" = "0" ]; then info "Warnung bei abgewiesenen Anrufen ausgeschaltet"; else ok "Warnung bei abgewiesenen Anrufen aktiv"; fi
  if [ -n "$(eff_env ALERT_MAIL_TO)" ]; then ok "Warnungen per E-Mail eingerichtet"; else info "Warnungen nur in der Weboberfläche und im Log (ALERT_MAIL_TO leer)"; fi
  if grep -Eq '^(ENTRA_CLIENT_SECRET|CLIENT_SECRET|GUI_CLIENT_SECRET|GUI_OIDC_SECRET)=.+' .env; then warn "Client-Secret in der .env"; else ok "Kein Client-Secret in der .env"; fi
  if [ "$(stat -c %a .env 2>/dev/null)" = "600" ]; then ok ".env nur für den Besitzer lesbar"; else warn ".env-Rechte nicht 600 (chmod 600 .env)"; fi

  echo; echo "== Host =="
  if ss -ltnH 2>/dev/null | awk '{print $4}' | grep -Eq '(^|[^0-9])(0\.0\.0\.0|\*|\[::\]):8021$'; then
    warn "Event Socket (8021) lauscht auf allen Adressen"
  else ok "Event Socket nur lokal"; fi
  port="$(get_env GUI_BIND)"; port="${port:-127.0.0.1:8088}"
  case "$port" in
    127.*|localhost*|\[::1\]*) ok "Weboberfläche nur lokal ($port, Zugriff über Reverse Proxy)" ;;
    10.*|192.168.*|172.1[6-9].*|172.2[0-9].*|172.3[01].*) ok "Weboberfläche nur im internen Netz ($port, z. B. Docker-Bridge für den Reverse Proxy)" ;;
    *) warn "Weboberfläche lauscht auf $port – nur hinter Reverse Proxy betreiben" ;; esac
  if [ "$(id -u)" = 0 ]; then
    if nft list table inet freeswitch_teams >/dev/null 2>&1; then ok "Firewall-Tabelle freeswitch_teams geladen"
    else warn "Firewall-Tabelle fehlt (sudo scripts/firewall.sh)"; fi
    if [ -f /etc/nftables.d/freeswitch-teams.nft ]; then ok "Firewall bleibt nach Neustart erhalten"
    else warn "Firewall nicht dauerhaft (siehe Ausgabe von scripts/firewall.sh)"; fi
    ssh_pw="$(ssh_password_auth)"
    case "$ssh_pw" in
      no)  ok "SSH nur mit Schlüssel" ;;
      yes) warn "SSH erlaubt Passwörter (PasswordAuthentication no setzen)" ;;
      *)   info "SSH-Einstellung nicht lesbar" ;;
    esac
    if command -v sshd >/dev/null 2>&1 && sshd -T 2>/dev/null | grep -Eqi '^permitrootlogin yes$'; then
      warn "SSH erlaubt root mit Passwort (PermitRootLogin)"
    fi
  else
    info "Firewall und SSH nur als root prüfbar"
  fi
  echo
  if [ "$AUDIT_WARN" -eq 0 ]; then echo "Ergebnis: keine Warnungen"; else echo "Ergebnis: $AUDIT_WARN Warnung(en)"; fi
}

# PasswordAuthentication von sshd: yes, no oder leer (unbekannt).
# sshd -T scheitert, wenn /run/sshd fehlt (z. B. Socket-Aktivierung ohne offene Sitzung);
# dann zählt der erste Eintrag in den Konfigurationsdateien, wie bei sshd selbst.
ssh_password_auth() {
  local v=""
  if command -v sshd >/dev/null 2>&1; then
    v="$(sshd -T 2>/dev/null | awk 'tolower($1)=="passwordauthentication"{print tolower($2); exit}' || true)"
  fi
  if [ -z "$v" ]; then
    v="$(cat /etc/ssh/sshd_config.d/*.conf /etc/ssh/sshd_config 2>/dev/null \
      | awk 'tolower($1)=="passwordauthentication"{print tolower($2); exit}' || true)"
    # Ohne Eintrag gilt der Standard von OpenSSH: Passwörter erlaubt
    if [ -z "$v" ] && [ -r /etc/ssh/sshd_config ]; then v=yes; fi
  fi
  printf '%s' "$v"
}

# Firewall nach einem Update neu laden, wenn sie schon eingerichtet ist (nur als root)
refresh_firewall() {
  [ "$(id -u)" = 0 ] || return 0
  command -v nft >/dev/null 2>&1 || return 0
  nft list table inet freeswitch_teams >/dev/null 2>&1 || return 0
  if scripts/firewall.sh >/dev/null; then
    if [ -f /etc/nftables.d/freeswitch-teams.nft ]; then
      scripts/firewall.sh --print > /etc/nftables.d/freeswitch-teams.nft
    fi
    echo "Firewall neu geladen."
  else
    echo "WARNUNG: Firewall konnte nicht neu geladen werden, alte Regeln bleiben aktiv." >&2
  fi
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
  echo
  cmd_audit | grep -E '^(WARNUNG|Ergebnis)' || true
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
  if [ -d .git ]; then git_repo rev-parse HEAD > "$OPS_DIR/rollback-rev"; fi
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
    git_repo checkout "$(cat "$OPS_DIR/rollback-rev")" -- conf docker-compose.yml docker scripts deploy
    echo "Konfiguration auf $(cut -c1-7 "$OPS_DIR/rollback-rev") zurückgesetzt."
  fi
  docker compose up -d --no-build
  if wait_healthy; then echo "Rollback erfolgreich."; else echo "WARNUNG: Nach dem Rollback nicht alle Dienste healthy." >&2; exit 1; fi
}

cmd_update() {
  check_no_secret
  cmd_backup
  save_rollback_point
  if [ -d .git ]; then git_repo pull --ff-only -q || echo "Hinweis: git pull fehlgeschlagen, nur die Images werden aktualisiert."; fi
  check_no_secret
  docker compose pull
  docker compose up -d --no-build
  echo "Warte auf gesunde Dienste …"
  if wait_healthy; then
    refresh_firewall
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

cmd_logs() {
  local n="${1:-40}"
  case "$n" in ''|*[!0-9]*) n=40 ;; esac
  docker compose logs --no-color --no-log-prefix --tail "$n" 2>&1 | sed 's/\x1b\[[0-9;]*m//g'
}

case "${1:-}" in
  status) cmd_status ;;
  audit) cmd_audit ;;
  logs) cmd_logs "${2:-}" ;;
  update) cmd_update ;;
  rollback) cmd_rollback ;;
  backup) cmd_backup ;;
  log) cmd_log "${2:-}" ;;
  *) echo "Aufruf: $0 status|audit|update|rollback|backup|log [freeswitch|gui]|logs [zeilen]" >&2; exit 2 ;;
esac
