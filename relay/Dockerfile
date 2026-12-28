# À construire depuis la racine du dépôt : docker build -f relay/Dockerfile .
FROM rust:1-alpine AS build
WORKDIR /src
COPY relay/Cargo.toml relay/Cargo.lock ./
COPY relay/src ./src
RUN cargo build --release --locked

FROM alpine:3.21
RUN adduser -D -H -u 10001 relay && install -d -o relay -g relay /data
COPY --from=build /src/target/release/scriptor-relay /usr/local/bin/scriptor-relay
COPY app /app
USER relay
# SQLite écrit ses fichiers temporaires dans le volume : le reste peut être en lecture seule.
ENV SQLITE_TMPDIR=/data
ENV SCRIPTOR_RELAY_LISTEN=0.0.0.0:8080 SCRIPTOR_RELAY_DATABASE=/data/relay.db SCRIPTOR_RELAY_APP=/app
LABEL org.opencontainers.image.source=https://github.com/benja971/scriptor
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO /dev/null http://127.0.0.1:8080/health
ENTRYPOINT ["scriptor-relay"]
