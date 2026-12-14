.PHONY: web build build-release test fmt fmt-check clippy check install clean

web:
	cd web && (pnpm install --frozen-lockfile || pnpm install) && pnpm build

build: web
	cargo build -p bit-cli

build-release: web
	cargo build --release -p bit-cli

test:
	cargo test --workspace

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

check: fmt-check clippy test

install: web
	cargo install --path crates/bit-cli

clean:
	cargo clean
