FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM alpine:3.21
RUN adduser -D -H -u 10001 relay && install -d -o relay -g relay /data
COPY --from=build /src/target/release/scriptor-relay /usr/local/bin/scriptor-relay
USER relay
ENV SCRIPTOR_RELAY_LISTEN=0.0.0.0:8080 SCRIPTOR_RELAY_DATABASE=/data/relay.db
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s CMD wget -qO /dev/null http://127.0.0.1:8080/health
ENTRYPOINT ["scriptor-relay"]
