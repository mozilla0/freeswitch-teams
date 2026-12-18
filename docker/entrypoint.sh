#!/bin/sh
set -eu

# Eigene Befehle erlauben, z. B. "docker compose run --rm freeswitch sh"
if [ "$#" -gt 0 ]; then
  exec "$@"
fi

# Arbeitsverzeichnisse anlegen (bei read_only liegen sie auf tmpfs)
mkdir -p /var/lib/freeswitch/work/storage /var/lib/freeswitch/work/cache /var/lib/freeswitch/work/recordings \
         /run/freeswitch /var/log/freeswitch
chown freeswitch:freeswitch /var/lib/freeswitch/work /var/lib/freeswitch/work/storage /var/lib/freeswitch/work/cache \
      /var/lib/freeswitch/work/recordings /run/freeswitch /var/log/freeswitch

/usr/local/bin/fs-prepare.sh all

echo "Starte FreeSWITCH für $SBC_FQDN"
# -nf ohne -nc: im Vordergrund, Log über die Konsole nach stdout (docker logs)
exec /usr/local/freeswitch/bin/freeswitch \
  -u freeswitch -g freeswitch \
  -nonat -nf \
  -conf /etc/freeswitch \
  -log /var/log/freeswitch \
  -db /var/lib/freeswitch/db \
  -run /run/freeswitch \
  -storage /var/lib/freeswitch/work/storage \
  -cache /var/lib/freeswitch/work/cache \
  -recordings /var/lib/freeswitch/work/recordings
