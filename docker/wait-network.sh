#!/bin/sh
# Wartet beim Start, bis Netz und DNS bereit sind (aufgerufen von entrypoint.sh).
# FreeSWITCH ermittelt lokale IP, öffentliche IP und DNS-Server nur beim Start. Startet
# es nach einem Neustart des Hosts zu früh (z. B. DHCP verzögert), bleiben die Profile
# und Gateways unten, auch wenn das Netz später da ist.
# Ende mit Fehler nach NETWORK_WAIT_SECONDS: Docker startet den Container dann neu
# (restart: unless-stopped) und übernimmt dabei die aktuelle /etc/resolv.conf des Hosts.
set -eu

TEAMS_HOST=sip.pstnhub.microsoft.com
WAIT="${NETWORK_WAIT_SECONDS:-60}"
ROUTE_FILE="${ROUTE_FILE:-/proc/net/route}"
case "$WAIT" in ''|*[!0-9]*) echo "FEHLER: NETWORK_WAIT_SECONDS muss eine Zahl sein" >&2; exit 1 ;; esac
[ "$WAIT" -gt 0 ] || exit 0

resolves() { timeout 5 getent ahostsv4 "$1" >/dev/null 2>&1; }

# Gibt aus, was noch fehlt (leer = bereit)
missing() {
  # Standardroute: Spalte 2 (Ziel) und 8 (Maske) sind 0
  if [ -z "${LOCAL_IP:-}" ] && ! awk 'NR > 1 && $2 == "00000000" && $8 == "00000000" { ok = 1 } END { exit !ok }' "$ROUTE_FILE"; then
    echo "keine IPv4-Standardroute"
  elif ! resolves "$TEAMS_HOST"; then
    echo "DNS löst $TEAMS_HOST nicht auf"
  elif [ -z "${PUBLIC_IP:-}" ] && ! resolves "${SBC_FQDN:?SBC_FQDN ist nicht gesetzt}"; then
    echo "DNS löst $SBC_FQDN nicht auf"
  fi
}

start="$(date +%s)"
last=""
while :; do
  reason="$(missing)"
  if [ -z "$reason" ]; then
    [ -z "$last" ] || echo "Netz ist bereit"
    exit 0
  fi
  if [ $(($(date +%s) - start)) -ge "$WAIT" ]; then
    echo "FEHLER: Netz nach $WAIT Sekunden nicht bereit ($reason) – Container wird beendet und von Docker neu gestartet" >&2
    exit 1
  fi
  [ "$reason" = "$last" ] || echo "Warte auf Netz: $reason"
  last="$reason"
  sleep 2
done
