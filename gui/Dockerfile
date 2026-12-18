# Weboberfläche für den FreeSWITCH-Teams-SBC (Rust)
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Abhängigkeiten vorab bauen (Cache)
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src
COPY src ./src
COPY web ./web
RUN touch src/main.rs && cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 sbcgui \
    && useradd --system --uid 10001 --gid sbcgui --home-dir /nonexistent --shell /usr/sbin/nologin sbcgui \
    && mkdir -p /var/lib/freeswitch-teams \
    && chown sbcgui:sbcgui /var/lib/freeswitch-teams
COPY --from=build /src/target/release/sbc-gui /usr/local/bin/sbc-gui
USER sbcgui
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS "http://${GUI_BIND:-127.0.0.1:8088}/healthz" >/dev/null || exit 1
ENTRYPOINT ["/usr/local/bin/sbc-gui"]
