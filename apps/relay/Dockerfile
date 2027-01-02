# À construire depuis la racine du dépôt : docker build -f apps/relay/Dockerfile .
FROM rust:1-alpine AS build
WORKDIR /src
COPY packages/app-version ./packages/app-version
COPY apps/relay/Cargo.toml apps/relay/Cargo.lock ./apps/relay/
COPY apps/relay/src ./apps/relay/src
RUN cargo build --release --locked --manifest-path apps/relay/Cargo.toml

FROM alpine:3.21
RUN adduser -D -H -u 10001 relay && install -d -o relay -g relay /data
COPY --from=build /src/apps/relay/target/release/mnesie-relay /usr/local/bin/mnesie-relay
COPY packages/interface /app
USER relay
# SQLite écrit ses fichiers temporaires dans le volume : le reste peut être en lecture seule.
ENV SQLITE_TMPDIR=/data
ENV MNESIE_RELAY_LISTEN=0.0.0.0:8080 MNESIE_RELAY_DATABASE=/data/relay.db MNESIE_RELAY_APP=/app
LABEL org.opencontainers.image.source=https://github.com/benja971/mnesie
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO /dev/null http://127.0.0.1:8080/health
ENTRYPOINT ["mnesie-relay"]
