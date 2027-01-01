FROM scratch AS runtime

LABEL org.opencontainers.image.title="system-configuration-operator" \
      org.opencontainers.image.description="Controller that keeps the OS configuration of EKS managed node group nodes in line with NodeConfiguration custom resources" \
      org.opencontainers.image.version="0.2.0" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.base.name="scratch" \
      org.opencontainers.image.deprecated="false"

ARG TARGETARCH
COPY --chmod=755 system-configuration-operator-linux-${TARGETARCH} /app/system-configuration-operator
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/app/system-configuration-operator"]
