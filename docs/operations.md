# v1 部署、备份与发布

已有正式实例的日常程序/Web升级按[生产发行操作](production-release.md)和[自动化契约](../spec/automated-release-deployment.md)执行。以下初始化、账号管理和恢复命令保留；不得在自动部署租约未结束时手工替换程序或恢复数据库。

状态：2026-11-07 已将 0.1.0 候选服务部署到 `https://memo.djhx.site`，完成公网 TLS、同步与 SSE 烟测；后续已随 0.1.4 升级到同步协议 2。云部署证据见 [部署记录](cloud-deployment.md)，本机异地加密备份见 [说明](backup-local.md)；关机期间的异地 RPO、真实云主机故障恢复及完整 v1 验收不因部署成功而通过。原有隔离备份/恢复检查见 [server-validation](server-validation.md)。

## 1. 单实例部署

服务端部署于 Debian 12，自有服务器单实例 Go 服务，由 systemd 管理；反向代理提供 HTTPS。数据库放持久本地磁盘，服务账号最小权限，运行参数与数据分离。运行配置包含监听地址、数据库路径、独立 epoch 元数据路径、注册开关/邀请策略、限流及可信代理。当前日志仅记录启动地址及安全错误，不提供请求正文/认证字段日志，也没有动态日志级别。

备份运行元数据与 SQLite 分开管理，恢复数据库时按下文轮换 epoch。token、密码、邀请码不得进入版本库、进程参数日志或访问日志。

反向代理限制请求体为 8MiB（认证请求可更小），配置 SSE 不缓冲、允许长连接和大于 15 秒的空闲时限。/healthz 检测进程和数据库基本可用性，不返回配置或凭据。

提供本机管理入口生成/吊销邀请码、重置密码并吊销会话、停服轮换恢复 epoch、创建一致备份。管理命令只对服务器操作者开放。可选的[实例管理中心](instance-admin-guide.md)默认关闭，须显式配置来源并在主机签发认领码。管理页面不提供数据库下载、恢复、用户代登录或正文浏览。

## 2. 备份目标

v1 自用上线前必须具备异地备份并完成一次恢复演练：目标 RPO ≤24 小时、RTO ≤2 小时。RPO 是服务器故障可能损失的最近云数据窗口，不是对全部未同步输入的保证。

每天加密备份，保留最近 7 个日恢复点和 4 个周恢复点，升级前额外备份。绑定附件根后按第 6 节停写并成套归档数据库与图片。单独拉取旧 SQLite 快照的任务不能接收这种归档。接收端须核实异地副本可解密、可完整恢复，私钥分开保管。接收端离线只能补拉云端仍保留的归档，期间异地 RPO 无保证。

备份任务失败应通知操作者，检查最近成功时间及恢复可读性。应用依赖本地和云端多副本并不代替异地备份。Litestream 连续备份后置，满足实际需要时另立 ADR；当前未配置第三方存储服务。

## 3. 恢复流程

1. 确认生产部署租约、备份和维护任务不冲突。暂停定时任务，停止对外写入和服务进程，保全现有数据库及 WAL、对象根、独立运行元数据和诊断材料。
2. 在隔离位置还原已验证的完整备份，核对完整性、schema 版本、账号数据、样本笔记和图片。绑定附件的实例必须走第 6 节成套恢复流程。
3. 使用恢复命令生成的新 epoch，不能复用旧代次或让旧服务继续写入。保留新库、对象根和该 epoch 的配对关系。
4. 核对配置和权限后隔离启动，验证健康、登录、Push/Pull 和 SSE，并确认恢复前的分享链接失效。数据库含站长身份时，在隔离环境重设站长密码，核对邀请、账号限制和设置。通知恢复范围与备份时间。
5. 用带旧游标和待发内容的测试客户端验证 epoch 拒绝旧推送、保全本地恢复空间及重新拉取。
6. 验证通过再开放服务、恢复定时备份。按选择将恢复空间内容以新 ID 导入，不直接重放旧 outbox。记录实际数据损失窗口和恢复耗时。

每次版本迁移前备份；恢复演练至少首次上线前和重要存储/迁移变更后执行。季度复核备份可恢复性。数据库损坏、误删服务器和误恢复都需有对应演练记录。所有备份和客户端都不存在的内容无法保证恢复，产品不作“任何情况下永不丢数据”的绝对承诺。

## 4. 发布与回退

迁移 009 引入站长身份、策略、审计和任务回执，管理页面关闭时也会执行数据库迁移。schema 8 二进制不能直接使用 schema 9。升级前必须确认迁移授权、成套备份和保留升级后写入的回退策略。旧库恢复会带回当时的站长口令哈希与站点策略。旧版备份必须按实际版本校验。

发行产物和授权按[生产发行操作](production-release.md)执行。Windows、Linux、Android 支持的安装渠道和授权差异见[更新规范](../spec/automatic-updates.md)。Android 保持发布签名身份，密钥不得入仓库。Windows 无代码签名时如实记录系统提示和发布来源。

Linux 安装说明列出 WebView/AppIndicator 依赖及 GNOME 扩展要求；窗口无法隐藏/恢复属于发布阻断问题。Windows 验证 WebView2 缺失时安装流程。真实设备之外的发行版或架构不标记为已验证。

服务端升级先备份，停止写入后迁移，保留旧二进制。只在 schema 向后兼容时回退二进制；还原旧数据库按恢复流程轮换 epoch。客户端遇到高版本 schema 禁止自动降级。发布前检查 [validation](validation.md)；连续 7 天自用已由维护者确认完成。

迁移 008 引入 `devices.hidden_at`。schema 7 程序不能直接打开 schema 8。保留当前数据库回退时，兼容构建须在重登事务中同时清除隐藏和吊销标记，不能仅提高版本上限。不得用旧库覆盖升级后的写入。设备迁移和快照允许名单调整本身均不需要清库或轮换 epoch。[迁移与回退验证](research/client-0.2.13-fix-validation.md#3-生产更新与回退)

## 5. 独立实例首次安装

以下为单独部署的示例。受自动部署控制器管理的生产实例必须遵守[部署租约和恢复流程](production-release.md)，禁止套用首次安装命令直接切换生产。

Go 服务端已提供真实 CLI，工程入口与检查见 [server](../server/README.md) 及 [server-validation](server-validation.md)。下列是首次安装步骤，已有实例升级必须先按第 4 节保全数据。当前云主机为 Debian 12 amd64，Nginx 配置已对应 `memo.djhx.site`，使用现有 `/etc/letsencrypt/live/djhx-wildcard/` 通配符证书；其他实例须自行替换域名与证书路径。

```sh
# 在开发机 server/ 中构建，不要求云端安装 Go 或 C 编译器。
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -o ../dist/memo-server-linux-amd64 ./cmd/memo-server
```

将二进制、许可证 [THIRD_PARTY_NOTICES](../server/THIRD_PARTY_NOTICES.txt)、[systemd 单元](../server/deploy/djhx-memo.service) 和 [Nginx 样例](../server/deploy/nginx.conf) 复制到服务器。云主机若是 ARM64，将构建的 `GOARCH` 改为 `arm64` 并在该架构验证。

```sh
sudo useradd --system --home /var/lib/djhx-memo --shell /usr/sbin/nologin djhx-memo
sudo install -m 0755 memo-server-linux-amd64 /usr/local/bin/memo-server
sudo install -d -o djhx-memo -g djhx-memo -m 0700 /var/lib/djhx-memo/db /var/lib/djhx-memo/runtime /var/lib/djhx-memo/backups
sudo install -m 0644 djhx-memo.service /etc/systemd/system/djhx-memo.service
sudo systemctl daemon-reload
sudo systemctl enable --now djhx-memo
curl --fail http://127.0.0.1:8080/healthz
sudo install -m 0644 nginx.conf /etc/nginx/conf.d/memo.djhx.site.conf
sudo nginx -t
sudo systemctl reload nginx
# reload 异步切换 worker；等待此地址返回 200 后再确认部署成功。
curl --fail https://memo.djhx.site/healthz
sudo -u djhx-memo /usr/local/bin/memo-server invite-create --db /var/lib/djhx-memo/db/memo.db --epoch-file /var/lib/djhx-memo/runtime/epoch
```

配置 HTTPS 后通过外网根 URL 验证 healthz、注册、Push/Pull 与 SSE。部署前保全原配置，验证既有站点仍可用。旧文件名 `zz-djhx-memo.conf` 通过排序保留现有443默认主机；改为域名命名时，先将原默认HTTPS站点的监听显式标为 `default_server`，再移走旧文件，不能同时加载两份 memo 配置。生产应用仅允许来自可信代理的 `X-Forwarded-Proto: https`；样例仅信任本机代理，并由 Nginx 覆盖 `X-Forwarded-For`，不转发不可信链。不要把服务端口开放到公网。客户端 URL 使用 HTTPS 根路径。邀请码只显示一次，妥善传给受邀者，不能写入日志或仓库。

官网由 `website/` 构建，静态产物放在 `/var/www/memo.djhx.site/`，该路径可为指向版本目录的原子切换软链接；Nginx只需读取权限。部署时只上传构建目录，不上传源码、环境配置或密钥。首页使用 `no-cache`，带哈希的 `/assets/` 可长期缓存；`/v1` 与 `/healthz` 保持转发。先完成 `nginx -t`、静态首页/资源与缺失资源、API鉴权及健康检查，再确认reload成功。失败恢复原配置及静态目录链接，并验证旧站点与API；不为更新官网重启Go服务或替换数据库/epoch。实际部署见[官网发布记录](operations/website-deployment.md)。

密码重置不接收密码参数或环境变量，要求真实终端隐藏输入，二次确认后吊销所有设备：

```sh
sudo -u djhx-memo /usr/local/bin/memo-server password-reset --db /var/lib/djhx-memo/db/memo.db --epoch-file /var/lib/djhx-memo/runtime/epoch --username USERNAME
```

服务进程一秒检查一次 SSE 凭据，因此管理命令重置后已有流也会断开；通过 API 吊销的连接立即通知关闭。

## 6. 一致快照与恢复命令

笔记分享默认关闭，启动参数和脱敏管理命令见[服务端说明](../server/README.md#笔记分享默认关闭)。启用前验证 HTTPS 代理的 `/s/` 路由、缓存及日志。需永久停用链接时，先暂停公开路由，再用 `share-revoke` 撤销。数据库恢复时必须在对外服务前完成 epoch 轮换，并验证恢复前签发的链接返回 404。

### 已绑定附件根的实例

1. 人工操作前核对部署租约，暂停定时成套备份并确认备份服务已停止。停写后以数据所有者运行 `attachments-backup`，输出到独立新目录。使用 `attachments-verify` 核对数据库、迁移、对象根、文件集合与摘要，拒绝不完整的归档。
2. 加密并异地保存整个 `paired/`。接收端认证解密，先核对 tar 条目路径和类型，再在新的私有目录解包并复验。云端同盘副本、仅解析 CMS 或旧单库拉取任务均不能证明异地恢复成功。
3. 用 `attachments-restore` 恢复到不存在的独立目标，检查新 epoch 和 `restore.ready`，按第 3 节验证并切换。不得仅替换 SQLite 或混用原对象根。脚本和操作条件见[成套备份任务](../server/deploy/backup-paired-cloud.sh)、[隔离演练](operations/image-attachments-offline-operations.md)和[试点记录](releases/0.2.10-production-pilot.md)。

### 旧单库恢复点

仅未绑定附件根的旧实例可用 `backup` 创建单库一致快照，详见[旧备份与密钥说明](backup-local.md)。恢复时停服、保全原数据库及 WAL，校验独立快照并用 `epoch-rotate` 生成新代次。禁止在 WAL 写入期间只复制主文件。正常重启保持 epoch，旧库缺失独立 epoch 时拒绝启动。

本机自动测试覆盖快照可打开、幂等记录恢复、高版本及校验保护、丢失 epoch 保护；目标 Debian 12 的 systemd、Nginx、公网证书与同步烟测见 [云部署记录](cloud-deployment.md)。隔离恢复演练不等同真实云主机故障恢复或持续满足 RPO/RTO，检查边界必须分别记录。

生产实例的主机和服务参数见[实例布局](operations/production-layout.md)。备份与迁移的实际结果见[运维记录](research/client-0.2.13-fix-validation.md#3-生产更新与回退)。
