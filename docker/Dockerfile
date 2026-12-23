# FreeSWITCH als Session Border Controller für Microsoft Teams Direct Routing
# Wird komplett aus dem Quellcode gebaut, es braucht also keinen SignalWire-Token.

ARG DEBIAN_VERSION=bookworm

############################
# Build-Stage
############################
FROM debian:${DEBIAN_VERSION}-slim AS build

ARG FREESWITCH_VERSION=v1.11.5
ARG SOFIA_SIP_VERSION=v1.13.20
ARG SPANDSP_VERSION=v3.1.2

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates git build-essential automake autoconf libtool libtool-bin pkg-config \
      libssl-dev zlib1g-dev uuid-dev libpcre2-dev libedit-dev libsqlite3-dev \
      libcurl4-openssl-dev libspeex-dev libspeexdsp-dev libldns-dev libtiff-dev \
      libjpeg-dev libminiupnpc-dev libnatpmp-dev libsrtp2-dev libsndfile1-dev nasm yasm \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src

RUN git clone --depth 1 --branch ${SOFIA_SIP_VERSION} https://github.com/freeswitch/sofia-sip.git \
 && cd sofia-sip \
 && ./bootstrap.sh \
 && ./configure --prefix=/usr/local --with-pic --with-glib=no --without-doxygen --disable-stun \
 && make -j"$(nproc)" && make install

RUN git clone --depth 1 --branch ${SPANDSP_VERSION} https://github.com/freeswitch/spandsp.git \
 && cd spandsp \
 && ./bootstrap.sh \
 && ./configure --prefix=/usr/local --with-pic \
 && make -j"$(nproc)" && make install

RUN ldconfig

RUN git clone --depth 1 --branch ${FREESWITCH_VERSION} https://github.com/signalwire/freeswitch.git
COPY docker/modules.conf /usr/src/freeswitch/modules.conf
# Eigene Korrekturen an FreeSWITCH (siehe Kommentar in der jeweiligen Datei)
COPY docker/patches/ /usr/src/patches/
RUN cd freeswitch && for p in /usr/src/patches/*.patch; do git apply --verbose "$p"; done

RUN cd freeswitch \
 && ./bootstrap.sh -j \
 && PKG_CONFIG_PATH=/usr/local/lib/pkgconfig ./configure \
      --prefix=/usr/local/freeswitch \
      --disable-libvpx --disable-libyuv \
      --without-pgsql --disable-debug \
 && make -j"$(nproc)" \
 && make install \
 && rm -rf /usr/local/freeswitch/conf /usr/local/freeswitch/include \
 && find /usr/local/freeswitch/lib -name '*.la' -delete \
 && { strip --strip-unneeded /usr/local/freeswitch/bin/* /usr/local/freeswitch/lib/*.so* \
        /usr/local/freeswitch/lib/freeswitch/mod/*.so 2>/dev/null || true; }

############################
# Runtime-Stage
############################
FROM debian:${DEBIAN_VERSION}-slim

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates gettext-base openssl \
      libssl3 zlib1g libuuid1 libpcre2-8-0 libedit2 libsqlite3-0 libcurl4 \
      libspeex1 libspeexdsp1 libldns3 libtiff6 libjpeg62-turbo \
      libminiupnpc17 libnatpmp1 libsrtp2-1 libsndfile1 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /usr/local/lib/libsofia-sip-ua* /usr/local/lib/
COPY --from=build /usr/local/lib/libspandsp* /usr/local/lib/
COPY --from=build /usr/local/freeswitch /usr/local/freeswitch

RUN ldconfig \
 && ln -s /usr/local/freeswitch/bin/freeswitch /usr/local/bin/freeswitch \
 && ln -s /usr/local/freeswitch/bin/fs_cli /usr/local/bin/fs_cli \
 && missing="$(ldd /usr/local/freeswitch/bin/freeswitch /usr/local/freeswitch/lib/freeswitch/mod/*.so | grep 'not found' || true)" \
 && if [ -n "$missing" ]; then echo "Fehlende Bibliotheken:"; echo "$missing"; exit 1; fi \
 && groupadd --system freeswitch \
 && useradd --system --gid freeswitch --home-dir /var/lib/freeswitch --shell /usr/sbin/nologin freeswitch \
 && mkdir -p /var/lib/freeswitch/db /var/lib/freeswitch/work \
             /var/log/freeswitch /run/freeswitch /usr/local/freeswitch/sounds /usr/local/freeswitch/recordings \
 && chown -R freeswitch:freeswitch /var/lib/freeswitch /var/log/freeswitch /run/freeswitch /usr/local/freeswitch \
 && ln -s /run/freeswitch/fs_cli.conf /etc/fs_cli.conf \
 && mkdir -p /var/lib/freeswitch-teams \
 && chown 10001:10001 /var/lib/freeswitch-teams

COPY conf /etc/freeswitch
COPY docker/entrypoint.sh /usr/local/bin/entrypoint.sh
COPY docker/fs-prepare.sh /usr/local/bin/fs-prepare.sh
COPY docker/reload-tls.sh /usr/local/bin/reload-tls.sh
COPY docker/healthcheck.sh /usr/local/bin/healthcheck.sh
COPY docker/wait-network.sh /usr/local/bin/wait-network.sh
RUN chmod 0755 /usr/local/bin/entrypoint.sh /usr/local/bin/fs-prepare.sh /usr/local/bin/reload-tls.sh /usr/local/bin/healthcheck.sh /usr/local/bin/wait-network.sh

HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 CMD ["/usr/local/bin/healthcheck.sh"]

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
