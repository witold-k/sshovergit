# user_name        := env("USER")
# current_location := justfile()
current_dir      := justfile_directory()
module_name      := file_name(current_dir)
target_dir       := `cargo metadata --no-deps --format-version=1 | jq -r '.target_directory'`

default: build

clear:
    tmux clear-history || true
    clear

pull:
    python3 build.py github_pull

build:
    python3 build.py build-debug

build-release:
    python3 build.py build-release

gbuild: pull build

rbuild: pull build-release install

cover-setup:
    cargo install cargo-llvm-cov
    rustup component add llvm-tools-preview

cover:
	cargo llvm-cov --all-features --workspace --html

cover-lcov:
	cargo llvm-cov --all-features --workspace --lcov --output-path {{target_dir}}/coverage/lcov.info

cover-text:
	cargo llvm-cov --all-features --workspace

install:
	cargo build --release --bins
	cargo clippy --release --bins
	install -Dm755 {{target_dir}}/release/gitssh ~/bin/gitssh
	install -Dm755 {{target_dir}}/release/gitsshserver ~/bin/gitsshserver

fix:
    RUST_BACKTRACE=1 aifix -l rust -t fix_code -f {{current_dir}} -f {{current_dir}}/..

clean:
	rm Cargo.lock
	@cargo clean -p {{module_name}}

clean-all:
	@cargo clean

targetlist:
    rustup target list

e2e:
	cargo build --release --bins
	sudo python3 tests/e2e.py {{target_dir}}/release/gitssh {{target_dir}}/release/gitsshserver
