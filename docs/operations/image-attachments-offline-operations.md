# 图片附件离线运维演练（未用于生产）

适用于附件分支的 Linux schema 3 **隔离实例**。这是已实现的离线成套备份、核验与恢复命令，不是 `memo.djhx.site` 上线步骤。原图片分支在仅有 schema 3 的隔离入口上完成以下演练。0.2.10 的迁移链继续追加分享 `004`；本记录不授权切换服务、开放上传、启用引导或 GC。

## 停写并备份

1. 先停止整个隔离实例、同时停掉复用同一 SQLite/对象目录的管理命令和定时作业。仅暂停上传不等于停写。在 Linux 下以数据所有者执行；数据库与 epoch 必须为既有 `0600` 常规文件，对象目录为 `0700`。命令还获取服务 epoch 锁和附件根目录锁；不能替代对其他进程的排查。
2. 设置 `LAB` 为已有、可信的私有实验父目录，`MEMO` 为已构建并校验的绝对二进制路径。备份输出名必须不存在，且不能位于对象根目录中。不要复制运行中的 SQLite 单文件，不覆盖上一套已验证归档。

```bash
umask 077
"$MEMO" attachments-backup --db "$LAB/active/memo.sqlite" \
  --epoch-file "$LAB/active/runtime/epoch" --attachments-dir "$LAB/active/blobs" \
  --output "$LAB/paired-001"
"$MEMO" attachments-verify --archive "$LAB/paired-001"
```

归档由快照 SQLite、对象根标识、从相同 DB 读出的确切已发布代次，以及最后持久写入的 `complete.json` 组成。校验匹配 schema、迁移校验和、SQLite 完整性/外键、根 ID、对象名集合及每个文件的大小和摘要；缺失、多余文件、未完成清单均拒绝。不存在的数据库、schema 2 及错误 epoch 路径不会因上述操作被初始化/升级。常规 SQLite-only 备份不能替换该流程。

## 异地副本与独立恢复

- 成套目录先验证，再归档和加密。已有 [OpenSSL CMS 方案](../../server/deploy/backup-cloud.sh)可用于演练，但输入是**整套归档**，不是其中的 SQLite。对目标证书和容量作校验，用新的密文名称，验证成功才登记候选；密文离线传输，私钥只在恢复端使用。不要将未完成的输出同步为备份，也不把 `tar` 或 `openssl` 退出成功当作内容核验。
- 用可信接收端解密并在新私有目录中解包，检查条目类型和路径，再执行以下命令。`RECOVERY` 为独立私有演练目录，`restored-001` 必须不存在。恢复成功只产生新数据库、新对象目录、独立新 epoch 和 `restore.ready`；不会替换活动目录、连接代理或启动服务。新 epoch 与输出不可拆分到旧实例。

```bash
"$MEMO" attachments-verify --archive "$RECOVERY/paired-001"
"$MEMO" attachments-restore --archive "$RECOVERY/paired-001" \
  --output "$RECOVERY/restored-001"
test -f "$RECOVERY/restored-001/restore.ready"
```

- `TestAttachmentOfflineAdminBackupVerifyRestore` 用隔离 schema 3 数据走 CLI，将同套归档用一次性 RSA 接收证书与 AES-256-GCM 加密、复制到分离目录、解密、核验并恢复；篡改密文被拒绝。API 测试另外复开恢复目录，旧 epoch 得到 409，新 epoch 恢复完全相同的测试正文与图片。演练不读取生产数据、密钥或备份，也未验证真正远端传输及生产恢复时限。

## 正式启用前的门槛

按[附件生命周期](../../spec/attachment-lifecycle.md)验证服务端 schema 2→3→4→5 和成套归档。独立鉴权、同步、迁移评审，生产反代时限与限额，实际异地恢复和停写窗口需分别验收。维护者放行后才切换并单独对指定账号放量。当时 GC 关闭。

## Schema 6：无人值守回收

服务端升级、客户端不变。先保留旧版可恢复的成套备份；升级后启动真实实例一次以写入私有实例见证，再验证备份、解密与恢复。部署者决定启用时，给 **`djhx-memo-paired-backup.service`** 安装 [示例 drop-in](../../server/deploy/attachment-auto-gc.conf.example)，搭配本版[备份脚本](../../server/deploy/backup-paired-cloud.sh)和既有 timer。不是给 `serve` 加参数，也不是开放公共 GC 路由。默认关闭。

任务停写并持锁。备份脚本核验成套归档、加密并持久发布后才调用 `attachments-auto-gc`；只输出 `marked`（新开始观察）与 `retired`（本轮逻辑退休）数量。每周检查一次，每轮最多新标记 256 个、退休 256 个；不是删除引用后七天准时到账。失败时检查备份、实例路径及服务恢复状态，不要手动删除 `blob-*`、修改观察时间或移植见证。移除 drop-in 并重新加载 systemd 可停止后续回收，不撤销已提交的退休。降级到不支持 schema 6 的程序须走成套恢复，不能只换回旧二进制。参见[规范](../../spec/attachment-auto-gc.md)及[隔离验收](../verification/attachment-auto-gc-validation.md)。

- 停服并留存 schema 2 备份后，运行 `memo-server attachments-index --db <库> --epoch-file <epoch>` 追加迁移并补建现有笔记索引。核对 `incomplete=0`。
- Linux 使用 `serve --attachments-dir <绝对私有目录> --attachments-users <逗号分隔账号UUID>` 开放名单内读取。添加 `--attachments-uploads` 才开放上传。正式监听保持回环并经受信代理提供 HTTPS。暂停上传或关闭能力时，保留配对库、对象文件与成套归档。
- [Nginx 样例](../../server/deploy/nginx.conf) 为附件路径设置 3 MiB 请求体限制，关闭请求和响应缓冲，并保留 Go 的 60 秒上传总期限。Nginx 的 `client_body_timeout` 限制相邻读取间隔。上线前分别验证代理拦截、应用期限和正文/SSE 不受附件限制影响。
