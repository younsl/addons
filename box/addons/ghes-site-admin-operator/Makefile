BINARY     := ghes-site-admin-operator
CRATE_DIR  := crates/operator
WEB_DIR    := crates/ui/web
WEB_DIST   := $(WEB_DIR)/dist/app.js
WEB_SRC    := $(shell find $(WEB_DIR)/src -type f) $(WEB_DIR)/package-lock.json $(WEB_DIR)/vite.config.ts $(WEB_DIR)/tsconfig.json
VERSION    := $(shell grep -oE 'org\.opencontainers\.image\.version="[^"]+"' $(CRATE_DIR)/Dockerfile | cut -d'"' -f2)
REGISTRY   ?= ghcr.io/younsl
IMAGE      := $(REGISTRY)/$(BINARY)
COVER_MIN  ?= 70

.PHONY: all web build release run crd test coverage fmt lint clean \
        zigbuild-amd64 zigbuild-arm64 zigbuild docker-build docker-push help

.DEFAULT_GOAL := help

## all: fmt + lint + test + build
all: fmt lint test build

## web: build the console bundle the ui crate embeds
web: $(WEB_DIST)

$(WEB_DIST): $(WEB_SRC)
	cd $(WEB_DIR) && npm ci && npm run build

## build: compile debug binary
build: web
	cargo build --bin $(BINARY)

## release: compile optimized release binary
release: web
	cargo build --release --bin $(BINARY)

## run: run the operator against the current kubeconfig (needs GHES_URL and GHES_TOKEN)
run: web
	LOG_FORMAT=text cargo run --bin $(BINARY)

## crd: regenerate the CRDs in the Helm chart from the Rust types
crd:
	cargo run --quiet --bin crdgen

## test: run tests of every crate
test: web
	cargo test --workspace

## coverage: enforce minimum line coverage of the operator crate (cargo-llvm-cov)
coverage: web
	cargo llvm-cov -p $(BINARY) --fail-under-lines $(COVER_MIN)

## fmt: format code
fmt:
	cargo fmt --all

## lint: rustfmt check + clippy with warnings denied
lint: web
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

## clean: remove build artifacts
clean:
	cargo clean
	rm -rf $(WEB_DIR)/dist
	rm -f $(CRATE_DIR)/$(BINARY)-linux-*

## zigbuild-amd64: cross-compile static linux/amd64 binary
zigbuild-amd64: web
	cargo zigbuild --release --target x86_64-unknown-linux-musl --bin $(BINARY)
	cp target/x86_64-unknown-linux-musl/release/$(BINARY) $(CRATE_DIR)/$(BINARY)-linux-amd64

## zigbuild-arm64: cross-compile static linux/arm64 binary
zigbuild-arm64: web
	cargo zigbuild --release --target aarch64-unknown-linux-musl --bin $(BINARY)
	cp target/aarch64-unknown-linux-musl/release/$(BINARY) $(CRATE_DIR)/$(BINARY)-linux-arm64

## zigbuild: cross-compile both architectures
zigbuild: zigbuild-amd64 zigbuild-arm64

## docker-build: cross-compile both arches, then build multi-arch image (requires buildx)
docker-build: zigbuild
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(IMAGE):$(VERSION) -t $(IMAGE):latest $(CRATE_DIR)

## docker-push: cross-compile both arches, then build and push multi-arch image
docker-push: zigbuild
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(IMAGE):$(VERSION) -t $(IMAGE):latest --push $(CRATE_DIR)

## help: show this message
help:
	@grep -E '^## ' $(MAKEFILE_LIST) | sed 's/^## //' | column -t -s ':'
