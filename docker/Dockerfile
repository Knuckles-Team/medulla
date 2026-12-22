# Image for the native medulla-server executable.
#
# Stage 1 installs the built `medulla` wheel (staged in docker/wheels by the release
# workflow, else the exact published release) and takes the server executable it
# carries at medulla/_bin/medulla-server and the database library beside it, which
# the server loads from its own directory (MEDULLA-CONTRACT-R066.3.3). The final
# stage is a slim base carrying only those two files; it runs the server once, so an
# image whose server cannot load is never built.
#
# The image is a fixed point of its inputs (MEDULLA-CONTRACT-R053.14): both bases
# are pinned by digest, and every file this build creates or rewrites is stamped
# with SOURCE_DATE_EPOCH, so two builds of one tag give identical layers.
#
#   docker build -f docker/Dockerfile -t <registry>/medulla-server:<tag> .

FROM python:3.14-slim@sha256:cea0e6040540fb2b965b6e7fb5ffa00871e632eef63719f0ea54bca189ce14a6 AS builder
COPY --from=ghcr.io/astral-sh/uv:0.11.7@sha256:240fb85ab0f263ef12f492d8476aa3a2e4e1e333f7d67fbdd923d00a506a516a /uv /bin/uv
ARG EGS_VERSION=3.3.6
# Epoch that stamps every file this build creates; the release workflow pins it to
# the tagged commit time, and a standalone build still gets a fixed value.
ARG SOURCE_DATE_EPOCH=0
COPY docker/wheels/ /wheels/
RUN set -eu; \
    case "${EGS_VERSION}" in ''|*[!0-9.]*) echo 'EGS_VERSION must be numeric' >&2; exit 2 ;; esac; \
    uv venv /opt/venv; \
    wheel=$(ls /wheels/medulla-*.whl 2>/dev/null | head -n1 || true); \
    if [ -n "${wheel}" ]; then \
      uv pip install --no-deps --python /opt/venv/bin/python "${wheel}"; \
    else \
      uv pip install --no-deps --only-binary medulla --python /opt/venv/bin/python "medulla==${EGS_VERSION}"; \
    fi; \
    server=$(find /opt/venv -path '*/site-packages/medulla/_bin/medulla-server' -type f); \
    test -n "${server}" && test -x "${server}"; \
    library="$(dirname "${server}")/libduckdb.so"; \
    test -s "${library}"; \
    mkdir /server; \
    install -m 0755 "${server}" /server/medulla-server; \
    install -m 0644 "${library}" /server/libduckdb.so; \
    # Fixed point (MEDULLA-CONTRACT-R053.14): stamp the epoch onto everything this
    # stage created or rewrote so build-time mtimes never reach a layer.
    touch --no-dereference --date="@${SOURCE_DATE_EPOCH}" / /opt /root; \
    for d in /opt/venv /root/.cache /wheels /server; do \
      if [ -d "$d" ]; then \
        find "$d" -depth -exec touch --no-dereference --date="@${SOURCE_DATE_EPOCH}" {} +; \
      fi; \
    done

# Pinned by digest so the runtime base cannot move between the primary and
# reproduction builds (floating tags make the image a moving target).
FROM debian:bookworm-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc AS runtime
LABEL org.opencontainers.image.title="medulla-server" \
      org.opencontainers.image.description="Native Medulla server executable" \
      org.opencontainers.image.source="https://github.com/Knuckles-Team/medulla"
ENV GRAPH_SERVICE_PERSIST_DIR=/var/lib/medulla/data \
    GRAPH_SERVICE_TCP_ADDR=127.0.0.1:9100 \
    GRAPH_SERVICE_METRICS_ADDR=127.0.0.1:9101
ARG SOURCE_DATE_EPOCH=0
RUN set -eu; \
    groupadd --system --gid 10001 epistemic \
    && useradd --system --uid 10001 --gid epistemic \
        --home-dir /var/lib/medulla --shell /usr/sbin/nologin epistemic \
    && mkdir -p /var/lib/medulla/data \
    && chown -R epistemic:epistemic /var/lib/medulla \
    && for p in /etc/passwd /etc/group /etc/shadow /etc/subuid /etc/subgid; do \
         if [ -e "$p" ]; then touch --no-dereference --date="@${SOURCE_DATE_EPOCH}" "$p"; fi; \
       done \
    && touch --no-dereference --date="@${SOURCE_DATE_EPOCH}" /var/lib /var/lib/medulla /var/lib/medulla/data
COPY --from=builder /server/ /usr/local/bin/
RUN set -eu; \
    links=$(ldd /usr/local/bin/medulla-server /usr/local/bin/libduckdb.so); \
    if printf '%s\n' "${links}" | grep 'not found'; then exit 1; fi; \
    medulla-server --version; \
    touch --no-dereference --date="@${SOURCE_DATE_EPOCH}" /usr/local/bin /usr/local/bin/medulla-server \
      /usr/local/bin/libduckdb.so
VOLUME ["/var/lib/medulla/data"]
EXPOSE 9100 9101
# The runtime has no interpreter: probe the TCP port with bash.
HEALTHCHECK --interval=15s --timeout=3s --start-period=20s --retries=5 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/9100"]
WORKDIR /var/lib/medulla
USER 10001:10001
# Loopback-only by default; routable deployments set GRAPH_SERVICE_TCP_ADDR with TLS/mTLS and an auth secret.
ENTRYPOINT ["medulla-server"]
