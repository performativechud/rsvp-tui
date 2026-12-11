.PHONY: build release test lint install clean

build:
	cargo build

release:
	cargo build --release

test:
	cargo test

lint:
	cargo clippy --all-targets

install:
	cargo install --path .

clean:
	cargo clean
