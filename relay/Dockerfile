# The relay as an image: the program, and nothing it could be turned against. Built from the root of the
# repository, since it shares files with the core:
#   docker build -f relay/Dockerfile -t mugen-relay .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked --manifest-path relay/Cargo.toml && mkdir /data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/relay/target/release/mugen-relay /usr/local/bin/mugen-relay
COPY --from=build --chown=nonroot:nonroot /data /data
ENV MUGEN_RELAY_DATA=/data MUGEN_RELAY_LISTEN=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=10s --start-period=5s CMD ["mugen-relay", "health"]
ENTRYPOINT ["mugen-relay"]
