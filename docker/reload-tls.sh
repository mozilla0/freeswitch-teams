#!/bin/sh
# Übernimmt ein erneuertes Zertifikat.
# FreeSWITCH lädt Zertifikate nur beim Start eines SIP-Profils. Ein Profil-Neustart
# trennt laufende Gespräche auf diesem Profil, darum wird zuerst gewartet,
# bis keine Gespräche mehr aktiv sind (höchstens WAIT_MINUTES, Standard 120).
set -eu

WAIT_MINUTES="${WAIT_MINUTES:-120}"

/usr/local/bin/fs-prepare.sh tls

waited=0
while :; do
  calls="$(fs_cli -x 'show calls count' | grep -Eo '^[0-9]+' || echo 0)"
  [ "${calls:-0}" -eq 0 ] && break
  if [ "$waited" -ge "$WAIT_MINUTES" ]; then
    echo "Nach $WAIT_MINUTES Minuten immer noch $calls Gespräch(e) aktiv – Profile werden trotzdem neu gestartet."
    break
  fi
  echo "$calls Gespräch(e) aktiv, warte eine Minute ..."
  sleep 60
  waited=$((waited + 1))
done

fs_cli -x 'sofia profile teams restart'
fs_cli -x 'sofia profile peoplefone restart'
echo "Zertifikat übernommen."
