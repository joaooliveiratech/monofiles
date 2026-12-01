BINARY := monofiles
INSTALL_DIR := $(HOME)/.local/bin

.PHONY: all build release install-local test lint fmt clean

all: build

build:
	cargo build --release

install-local: build
	rm -f $(INSTALL_DIR)/$(BINARY)
	cargo uninstall $(BINARY) 2>/dev/null || true
	mkdir -p $(INSTALL_DIR)
	cp target/release/$(BINARY) $(INSTALL_DIR)/$(BINARY)
	cargo install --path . --force

test:
	cargo test

lint:
	cargo clippy --all-targets -- -D warnings

fmt:
	cargo fmt --all

clean:
	cargo clean
