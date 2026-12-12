#!/usr/bin/env bash
# 本机检查入口；依赖已安装的工具链，不启动 CI 或下载全局工具。
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-help}" in
  version)
    python3 scripts/manage-version.py check
    python3 scripts/check-docs.py
    ;;
  cli)
    cargo fmt --manifest-path cli/Cargo.toml --check
    cargo clippy --locked --manifest-path cli/Cargo.toml --all-targets -- -D warnings
    cargo test --locked --manifest-path cli/Cargo.toml
    ;;
  core)
    cargo fmt --manifest-path core/Cargo.toml --check
    cargo clippy --locked --manifest-path core/Cargo.toml --all-targets -- -D warnings
    cargo test --locked --manifest-path core/Cargo.toml
    ;;
  server)
    cd server
    test -z "$(gofmt -l .)"
    go vet ./...
    go test -race ./...
    golangci-lint run
    ;;
  integration)
    mkdir -p .local/server
    (cd server && CGO_ENABLED=0 go build -trimpath -o ../.local/server/memo-server ./cmd/memo-server)
    DJHX_SERVER_BIN="$PWD/.local/server/memo-server" cargo test --locked --manifest-path core/Cargo.toml --test server_integration -- --ignored --nocapture
    python3 server/scripts/smoke.py "$PWD/.local/server/memo-server"
    ;;
  desktop)
    cd desktop
    npm run check
    npm test
    npm run build
    cargo fmt --manifest-path src-tauri/Cargo.toml --check
    # GTK/WebKit development packages are needed; see docs/desktop-validation.md.
    cargo check --locked --manifest-path src-tauri/Cargo.toml
    ;;
  android)
    cd android
    ./gradlew --no-daemon detekt lintDebug testDebugUnitTest assembleDebug assembleRelease
    ;;
  web)
    cd web
    npm run check
    npm test
    npm run build
    ;;
  *)
    printf '%s\n' '用法：bash scripts/validate-local.sh version|cli|core|server|integration|desktop|android|web' 'Android JNI 与 Web 浏览器端到端测试见各模块 README。'
    exit 2
    ;;
esac
