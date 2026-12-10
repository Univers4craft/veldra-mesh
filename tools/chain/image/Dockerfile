# Test image of the Linux stages of the test chain (tools/chain/lib.sh): the
# binaries are built beforehand (no compilation in Docker, the build cache of
# the test machine serves), the rest is the real image's launcher.
ARG BASE=debian:trixie-slim
FROM ${BASE}
COPY veldrad veldra-e2e /usr/local/bin/
COPY veldra-docker.sh /usr/local/bin/veldra-docker
# The host's certificate bundle (the service refuses to start without one).
COPY ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
ENV VELDRA_RELAIS=1 \
    VELDRA_INSTALL_DIR=/donnees/bin \
    MALLOC_ARENA_MAX=2 \
    XDG_DATA_HOME=/donnees \
    HOME=/donnees \
    VELDRA_TELECHARGEMENTS=/telechargements \
    VELDRA_PARTAGES=/partages \
    VELDRA_JOURNAL=/donnees/journal.log \
    VELDRA_IROH_LOCAL=1 \
    PUID=1000 \
    PGID=1000
# No package installed (the test network has no Internet anyway); run
# with "docker run --init", which plays the part of tini.
ENTRYPOINT ["/usr/local/bin/veldra-docker"]
