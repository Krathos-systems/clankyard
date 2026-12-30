FROM rust:1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# The libraries first, in a layer of their own, so a change here does not build them again.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -r src
COPY assets assets
COPY src src
RUN touch src/main.rs && cargo build --release --locked

FROM debian:trixie-slim
RUN set -eux; \
    printf 'APT::Install-Recommends "false";\nAPT::Install-Suggests "false";\n' > /etc/apt/apt.conf.d/99minimal; \
    apt-get update; apt-get -y upgrade; \
    apt-get -y install ca-certificates iproute2 nftables openssh-client wireguard-tools; \
    apt-get clean; rm -rf /var/lib/apt/lists/*; \
    # Nothing here needs to become root.
    find / -xdev -perm /6000 -type f -exec chmod a-s {} +
COPY --from=build /src/target/release/clankyard-relay /usr/local/bin/
# Root, because it manages wg0. Compose drops every capability but NET_ADMIN.
USER root
CMD ["clankyard-relay"]
