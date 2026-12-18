# Weboberfläche für den FreeSWITCH-Teams-SBC (Rust)
# Build-Kontext ist das Repo-Wurzelverzeichnis (wegen CHANGELOG.md).
FROM rust:1-bookworm AS build
ARG GIT_COMMIT=dev
ARG BUILD_DATE=
WORKDIR /src/gui
COPY gui/Cargo.toml gui/Cargo.lock ./
# Abhängigkeiten vorab bauen (Cache)
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src
COPY CHANGELOG.md /src/CHANGELOG.md
COPY gui/src ./src
COPY gui/web ./web
COPY gui/tests ./tests
COPY conf/sounds /src/conf/sounds
RUN touch src/main.rs && GIT_COMMIT="$GIT_COMMIT" BUILD_DATE="$BUILD_DATE" cargo build --release \
 && mkdir -p /out/var/lib/freeswitch-teams

# Laufzeit: distroless, ohne Shell, als nonroot (UID 10001)
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/gui/target/release/sbc-gui /usr/local/bin/sbc-gui
# Gemeinsames Verzeichnis mit FreeSWITCH (Volume sbc-shared), beschreibbar für die GUI
COPY --from=build --chown=10001:10001 /out/var/lib/freeswitch-teams /var/lib/freeswitch-teams
USER 10001:10001
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/usr/local/bin/sbc-gui", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/sbc-gui"]
