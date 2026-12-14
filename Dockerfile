ARG RUNTIME=scratch
FROM node:26-alpine@sha256:86e5f875d14818ce8131f24a3e8936c20694140045b8f03b645e60534852424e AS ui
WORKDIR /ui
COPY ui/package.json ui/package-lock.json ./
RUN npm ci
COPY ui/ ./
RUN npm run build

FROM rust:1-alpine@sha256:5c7584b1eeb97b488e5124358520a0d1b00925a0a54c53b00d1175b1947430ef AS builder
WORKDIR /work
ARG UNIFORK_BUILD_COMMIT
ARG UNIFORK_BUILD_DATE
COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
COPY assets/ assets/
COPY --from=ui /ui/dist ui/dist
COPY ui/src/styles/tokens.css ui/src/styles/tokens.css
# The Alpine toolchain reports the native x86_64 or aarch64 musl target.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/work/target \
    target="$(rustc -vV | sed -n 's/^host: //p')" \
    && RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release --target "$target" \
    && cp "target/$target/release/unifork" /unifork \
    && install -d -m 0700 /data/unifork

FROM scratch AS release-binary
COPY --from=builder /unifork /unifork

FROM ${RUNTIME}
ARG OCI_TITLE=UniFork
ARG OCI_DESCRIPTION="UniFi policy-based routing manager"
ARG OCI_SOURCE=https://github.com/itwormz/unifork
ARG OCI_LICENSES=MIT
ARG OCI_VERSION
ARG UNIFORK_BUILD_COMMIT
ARG UNIFORK_BUILD_DATE
LABEL org.opencontainers.image.title="$OCI_TITLE" \
      org.opencontainers.image.description="$OCI_DESCRIPTION" \
      org.opencontainers.image.source="$OCI_SOURCE" \
      org.opencontainers.image.licenses="$OCI_LICENSES" \
      org.opencontainers.image.version="$OCI_VERSION" \
      org.opencontainers.image.revision="$UNIFORK_BUILD_COMMIT" \
      org.opencontainers.image.created="$UNIFORK_BUILD_DATE"
COPY --from=builder /unifork /unifork
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
# The data directory, owned by the runtime user so a new named volume
# starts out writable.
COPY --from=builder --chown=65532:65532 /data /var/lib
VOLUME /var/lib/unifork
EXPOSE 4188
USER 65532:65532
HEALTHCHECK CMD ["/unifork", "healthcheck"]
ENTRYPOINT ["/unifork"]
CMD ["serve"]
