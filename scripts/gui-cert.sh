#!/bin/sh
# Erzeugt das Zertifikat, mit dem sich die Weboberfläche bei Entra ID anmeldet.
#   secrets/entra.pem  Zertifikat + privater Schlüssel (bleibt auf dem Server, chmod 600)
#   secrets/cert.pem   nur das Zertifikat – in der App-Registrierung hochladen
#
# Aufruf auf dem Server im Repo-Verzeichnis:  sudo scripts/gui-cert.sh [Name]
# Der private Schlüssel verlässt den Server nie und gehört nicht ins Repo.
set -eu

cd "$(dirname "$0")/.."
NAME="${1:-Teams-SBC}"
DIR=secrets
GUI_UID=10001   # Benutzer im Container der Weboberfläche

mkdir -p "$DIR"
chmod 700 "$DIR"

if [ -f "$DIR/entra.pem" ] && [ "${FORCE:-0}" != "1" ]; then
  echo "FEHLER: $DIR/entra.pem existiert schon. Zum Erneuern: FORCE=1 $0" >&2
  echo "        (vorher README «Zertifikat erneuern» lesen)" >&2
  exit 1
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
umask 077

openssl req -x509 -newkey rsa:3072 -sha256 -days 730 -nodes \
  -subj "/CN=$NAME" \
  -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null

cat "$tmp/cert.pem" "$tmp/key.pem" > "$DIR/entra.pem.new"
mv "$DIR/entra.pem.new" "$DIR/entra.pem"
cp "$tmp/cert.pem" "$DIR/cert.pem"
chmod 600 "$DIR/entra.pem"
chmod 644 "$DIR/cert.pem"
if [ "$(id -u)" = "0" ]; then
  chown "$GUI_UID:$GUI_UID" "$DIR/entra.pem"
else
  echo "HINWEIS: Ohne root kann der Besitzer nicht gesetzt werden. Danach ausführen:"
  echo "         sudo chown $GUI_UID:$GUI_UID $DIR/entra.pem"
fi

echo
echo "Zertifikat erzeugt:"
openssl x509 -in "$DIR/cert.pem" -noout -subject -enddate
echo "SHA-1-Fingerabdruck: $(openssl x509 -in "$DIR/cert.pem" -noout -fingerprint -sha1 | cut -d= -f2 | tr -d ':')"
echo
echo "Nächster Schritt: $DIR/cert.pem in der App-Registrierung unter"
echo "«Zertifikate & Geheimnisse › Zertifikate» hochladen (oder scripts/entra-app.ps1 verwenden)."
