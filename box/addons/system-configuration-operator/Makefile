OPERATOR   := system-configuration-operator
AGENT      := system-configuration-agent
STORAGE    := system-configuration-storage
VERSION    := $(shell grep -oE 'org\.opencontainers\.image\.version="[^"]+"' crates/node-controller/Dockerfile | cut -d'"' -f2)
REGISTRY   ?= ghcr.io/younsl
COVER_MIN  ?= 70
TARGET_amd64 := x86_64-unknown-linux-musl
TARGET_arm64 := aarch64-unknown-linux-musl

.PHONY: all build release crd test emulator-test validate coverage fmt lint check clean \
        zigbuild-amd64 zigbuild-arm64 zigbuild docker-build docker-push help

.DEFAULT_GOAL := help

## all: fmt + lint + test + build
all: fmt lint test build

## build: compile debug binaries
build:
	cargo build --workspace

## release: compile optimized release binaries
release:
	cargo build --release --bin $(OPERATOR) --bin $(AGENT) --bin $(STORAGE)

## crd: regenerate the CRDs in the Helm chart from the Rust types
crd:
	cargo run --quiet --bin crdgen

## test: run the tests of every crate
test:
	cargo test --workspace

## emulator-test: run the storage AWS calls against a local EC2 and SSM emulator
emulator-test:
	crates/storage-controller/tests/aws-emulator/run.sh

## validate: check the example storage config file
validate:
	cargo run --quiet --bin $(STORAGE) -- validate --config crates/storage-controller/config.example.yaml

## coverage: enforce minimum line coverage of every crate (cargo-llvm-cov)
coverage:
	cargo llvm-cov -p $(OPERATOR) --fail-under-lines $(COVER_MIN)
	cargo llvm-cov -p $(AGENT) --fail-under-lines $(COVER_MIN)
	cargo llvm-cov -p $(STORAGE) --fail-under-lines $(COVER_MIN)

## fmt: format code
fmt:
	cargo fmt --all

## lint: rustfmt check + clippy with warnings denied
lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

## check: type-check without building
check:
	cargo check --workspace

## clean: remove build artifacts
clean:
	cargo clean
	rm -f crates/node-controller/$(OPERATOR)-linux-* crates/node-agent/$(AGENT)-linux-* crates/storage-controller/$(STORAGE)-linux-*

## zigbuild-amd64: cross-compile static linux/amd64 binaries
## zigbuild-arm64: cross-compile static linux/arm64 binaries
zigbuild-amd64 zigbuild-arm64: zigbuild-%:
	cargo zigbuild --release --bin $(OPERATOR) --bin $(AGENT) --bin $(STORAGE) --target $(TARGET_$*)
	cp target/$(TARGET_$*)/release/$(OPERATOR) crates/node-controller/$(OPERATOR)-linux-$*
	cp target/$(TARGET_$*)/release/$(AGENT) crates/node-agent/$(AGENT)-linux-$*
	cp target/$(TARGET_$*)/release/$(STORAGE) crates/storage-controller/$(STORAGE)-linux-$*

## zigbuild: cross-compile every binary for both architectures
zigbuild: zigbuild-amd64 zigbuild-arm64

## docker-build: cross-compile, then build every multi-arch image (requires buildx)
docker-build: zigbuild
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(OPERATOR):$(VERSION) -t $(REGISTRY)/$(OPERATOR):latest crates/node-controller
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(AGENT):$(VERSION) -t $(REGISTRY)/$(AGENT):latest crates/node-agent
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(STORAGE):$(VERSION) -t $(REGISTRY)/$(STORAGE):latest crates/storage-controller

## docker-push: cross-compile, then build and push every multi-arch image
docker-push: zigbuild
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(OPERATOR):$(VERSION) -t $(REGISTRY)/$(OPERATOR):latest --push crates/node-controller
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(AGENT):$(VERSION) -t $(REGISTRY)/$(AGENT):latest --push crates/node-agent
	docker buildx build --platform linux/amd64,linux/arm64 \
		-t $(REGISTRY)/$(STORAGE):$(VERSION) -t $(REGISTRY)/$(STORAGE):latest --push crates/storage-controller

## help: show this message
help:
	@grep -E '^## ' $(MAKEFILE_LIST) | sed 's/^## //' | column -t -s ':'
