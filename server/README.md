# Go 服务端

本分支拟随客户端 0.2.9 打包服务端 **0.1.5**，新增默认关闭的首次云同步快照能力，协议 2 与服务端 schema 2 不变。既有客户端仍可使用原同步接口。历史 0.1.4 发行见[发布验证](../docs/releases/0.1.4-validation.md)；0.1.5 的实际验证与上线限制见 [0.2.9 候选记录](../docs/releases/0.2.9-validation.md)。

已实现 v1 HTTP API、SQLite 权威存储、邀请码注册登录、设备管理、幂等 Push、固定上界 Pull、SSE、完整 ZIP 导出和本机管理命令。行为以 [spec](../spec/README.md) 为准；已有 [独立交叉评审](../docs/reviews/server-review.md) 及 core 联调，完整三端验收仍待完成。候选实例 `https://memo.djhx.site` 的实际部署检查见 [云部署记录](../docs/cloud-deployment.md)。

## 构建与本地运行

服务端当前以 Linux 为目标：`epoch.go` 使用 Unix `syscall.Flock`，不能直接在原生 Windows Go 环境编译。Windows 开发者使用 WSL2/Linux 虚拟机并按[Linux 公共入口](../docs/dev-setup-linux-portable.md)操作；不要将 Windows 桌面客户端能原生编译等同于服务端也已移植。

在 `server/` 中使用 Go 1.27.3：

```sh
go build -trimpath -o ../dist/memo-server-linux-amd64 ./cmd/memo-server
go vet ./...
go test -race ./...
golangci-lint run
python3 scripts/smoke.py ../dist/memo-server-linux-amd64
```

发布包从仓库根目录执行 `bash scripts/package-server.sh`，输出 `dist/server/djhx-memo-server-0.1.5-linux-amd64.tar.gz`、二进制、部署资料、许可证和 SHA-256 清单。版本与当前提交写入二进制及 `BUILD.txt`；此入口只构建，不连接或升级生产服务。

本地开发显式开启 HTTP，数据库和 epoch 分开存放，默认不开放跨域：

```sh
../dist/memo-server-linux-amd64 invite-create --db /tmp/djhx-dev/db/memo.db --epoch-file /tmp/djhx-dev/runtime/epoch
../dist/memo-server-linux-amd64 serve --dev-http --listen 127.0.0.1:8080 --db /tmp/djhx-dev/db/memo.db --epoch-file /tmp/djhx-dev/runtime/epoch
```

首条命令只在终端显示一次邀请码；不要把输出加入版本库、日志或截图。客户端服务器根 URL 为 `http://127.0.0.1:8080`，模拟器使用宿主机映射或 `adb reverse tcp:8080 tcp:8080`；注册接口见 [OpenAPI](../spec/openapi.yaml)。生产必须使用 HTTPS 反向代理，去掉 `--dev-http`。

### 首次快照试验（未发布、默认关）

仅在隔离实例重启 `serve` 时同时提供 `--bootstrap-dir "$RUN_DIR/bootstrap" --bootstrap-users "$USER_UUIDS"`。`RUN_DIR` 为存在的私有绝对运行目录；其 `bootstrap` 专用于该实例，权限 `0700`，不得与其他实例共享，须排除备份/导出及代理缓存。`USER_UUIDS` 是逗号分隔的合成账号 `user_id`，不是用户名或 token。只为允许列表广告能力。关闭时优雅停止再移除两参数启动，不能复用旧作业；异常退出后在同一实例私有目录启用时会清除残留，常态交由独占临时运行目录的服务管理器清理。诊断不记录快照响应和完整取页 URL。正式启用前遵循[验收与发布闸门](../docs/sync-snapshot-bootstrap-validation.md#3-性能与发布闸门)。

### 笔记分享（开发分支，默认关闭）

在隔离实例中为 `serve` 指定 `--share-origin https://shares.example.test` 才启用。可选 `--share-users` 接收逗号分隔的试点账号 UUID。TLS 代理应按[部署样例](deploy/nginx.conf)独立转发 `/s/`，验证安全头、禁用缓存和敏感 URI 日志，再对用户开放。服务端 schema 追加至 3，旧二进制不得直接打开迁移后的数据库。协议和恢复规则见[分享规范](../spec/share.md)。

`share-count` 可用 `--share-user`、`--share-note` 缩小范围，只输出计数。 `share-revoke` 必须指定 `--share-user` 或 `--share-all`，停用范围的链接也可撤销。 `share-clean` 每次清除最多 256 条无效凭据，不清除当前状态版本、签发摘要或任何笔记。命令均使用与服务相同的 `--db` 和 `--epoch-file`。

## 管理入口

所有命令均显式使用同一 `--db`、`--epoch-file`（默认分别为 `./data/memo.db`、`./runtime/epoch`），从部署账号执行：

| 命令 | 额外参数 | 行为 |
|---|---|---|
| `serve` | `--listen`、`--trusted-proxies`、`--dev-http` | 生产监听仅允许回环；只信任配置 CIDR 的代理转发头 |
| `invite-create` | `--ttl 168h` | 32 字节随机邀请码，一次性，默认 7 天过期 |
| `invite-revoke` | `--id UUID` | 以管理 ID 吊销邀请码 |
| `password-reset` | `--username NAME` | `/dev/tty` 隐藏输入并二次确认，原子吊销所有设备 |
| `backup` | `--output NEW_FILE` | 在线 `VACUUM INTO` 一致快照，不覆盖已有文件 |
| `check` | 无 | SQLite integrity_check |
| `epoch-rotate` | 无 | 持有实例锁后原子轮换独立 epoch，运行中拒绝 |

`serve` 可使用 `--registration-disabled` 停止注册；`--login-failures` 默认 5（IP 与账号各 15 分钟窗口）、`--register-attempts` 默认每 IP 每小时 5 次。限流在单进程内存保存，重启重新计数；反向代理同时限制连接。Argon2 请求并发上限 4，超额返回 503 和 Retry-After。HTTP 不输出请求正文或认证字段；CLI 失败只输出安全错误类别和路径，不能输出密码或正文。

`version` 输出版本与构建提交；可通过构建 `-ldflags "-X main.version=0.1.5 -X main.commit=GIT_SHA"` 注入发布信息。设备 last_seen_at 最多每分钟落盘一次。

附件分支的 `attachments-backup`、`attachments-verify`、`attachments-restore` 专用于 Linux schema 3 的隔离停写演练，需绝对路径，不能初始化或升级现有生产库。命令与验证边界见[附件离线运维](../docs/image-attachments-offline-operations.md)。

单实例锁位于 `<epoch-file>.lock`。运行时不要手动替换数据库或 epoch；已有数据库缺失 epoch 拒绝启动。迁移版本与 SHA-256 记录在数据库，发现高版本/校验错误时拒绝写入。

[部署与恢复](../docs/operations.md) · [实际检查记录](../docs/server-validation.md) · [依赖 ADR](../docs/adr/0006-server-dependencies.md)
