# Statically linked binary built via GitHub Actions cross-compilation (cargo-zigbuild)
FROM alpine:3.24 AS certs
RUN apk add --no-cache ca-certificates

FROM scratch AS runtime

LABEL org.opencontainers.image.title="ghes-site-admin-operator" \
      org.opencontainers.image.description="Manages GitHub Enterprise Server teams, organization roles, GitLab push mirrors, and actions synced from GitHub.com from Kubernetes custom resources" \
      org.opencontainers.image.version="0.4.0" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.base.name="scratch" \
      org.opencontainers.image.deprecated="false"

ENV SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt

ARG TARGETARCH
COPY --from=certs /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --chmod=755 ghes-site-admin-operator-linux-${TARGETARCH} /app/ghes-site-admin-operator
EXPOSE 8080 8081
USER 65532:65532
ENTRYPOINT ["/app/ghes-site-admin-operator"]
