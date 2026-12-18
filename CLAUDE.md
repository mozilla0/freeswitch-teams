# Regeln für dieses Repo

- **Sprache:** Doku und Code-Kommentare auf Deutsch, Schweizer Rechtschreibung (ss statt ß). Die Weboberfläche gibt es in Deutsch, Englisch, Französisch und Italienisch: neue Texte in `gui/web/i18n.js` in allen vier Sprachen (statisch per `data-i18n`, dynamisch mit `t()`), neue Einstellungen mit Bezeichnung und Erklärung in `FIELD_TEXT`, neue Meldungen des Servers in `SERVER_MESSAGES`.
- **Providerneutral:** Keine Provider- oder Firmennamen in Code, Konfiguration und Doku. Profil, Gateway und Variablen heissen `provider` bzw. `PROVIDER_*`.
- **Changelog-Pflicht:** Jede Änderung, die Nutzer oder Betrieb betrifft, kommt im selben Commit in `CHANGELOG.md` (Keep a Changelog, Abschnitte nur Neu / Geändert / Behoben / Sicherheit, Kopf `## [x.y.z] – JJJJ-MM-TT`).
- **Version:** Die oberste Version im Changelog ist die App-Version. `gui/Cargo.toml` (und `Cargo.lock`) mitziehen. SemVer: neue Funktion → Minor, Fehlerbehebung → Patch.
- **Checks vor jedem Commit:**
  - `cd gui && cargo fmt --check && cargo clippy --release -- -D warnings && cargo test --release`
  - `shellcheck -S warning docker/*.sh scripts/*.sh deploy/*.sh`
  - XML unter `conf/` muss wohlgeformt sein (`xmllint --noout`)
- **Commits:** direkt auf `main`. Commit-Titel und -Beschreibung im Antworttext nennen, keine separate Commit-Datei.
- **Anmeldung Weboberfläche:** nur über Entra ID (OIDC mit PKCE, Nonce, State), MFA-Pflicht über `amr` im Zugriffstoken des Scopes `api://<client-id>/access`, App-Rollen `SBC.Admin` / `SBC.Reader`. Die App meldet sich nur mit Zertifikat an (private_key_jwt). **Kein Client-Secret**, kein Passwort-Login, keine Abkürzungen um Prüfungen herum.
- **Geheimnisse:** nur in `.env` und `secrets/` auf dem Server, nie im Repo oder im Chat.
- **Frontend-Sicherheit:** CSP ohne Inline-Styles und -Skripte, Inhalte nur über `textContent`, keine externen Quellen.
