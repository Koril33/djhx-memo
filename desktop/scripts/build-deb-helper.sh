#!/bin/sh
set -eu
# The core emits an un-hashed rlib/cdylib. Keep the standalone helper's dependency
# graph separate so an incremental desktop build cannot link the wrong serde ABI.
target_dir=${CARGO_TARGET_DIR:-src-tauri/target}/deb-helper
cargo build --locked --manifest-path ../core/Cargo.toml --bin install-deb --release --target-dir "$target_dir"
mkdir -p src-tauri/linux/target
install -m 0755 "$target_dir/release/install-deb" src-tauri/linux/target/install-deb
install -m 0755 src-tauri/linux/check-apt-plan src-tauri/linux/target/check-apt-plan
