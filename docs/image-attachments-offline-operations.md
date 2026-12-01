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

- 成套目录先验证，再归档和加密。已有 [OpenSSL CMS 方案](../server/deploy/backup-cloud.sh)可用于演练，但输入是**整套归档**，不是其中的 SQLite。对目标证书和容量作校验，用新的密文名称，验证成功才登记候选；密文离线传输，私钥只在恢复端使用。不要将未完成的输出同步为备份，也不把 `tar` 或 `openssl` 退出成功当作内容核验。
- 用可信接收端解密并在新私有目录中解包，检查条目类型和路径，再执行以下命令。`RECOVERY` 为独立私有演练目录，`restored-001` 必须不存在。恢复成功只产生新数据库、新对象目录、独立新 epoch 和 `restore.ready`；不会替换活动目录、连接代理或启动服务。新 epoch 与输出不可拆分到旧实例。

```bash
"$MEMO" attachments-verify --archive "$RECOVERY/paired-001"
"$MEMO" attachments-restore --archive "$RECOVERY/paired-001" \
  --output "$RECOVERY/restored-001"
test -f "$RECOVERY/restored-001/restore.ready"
```

- `TestAttachmentOfflineAdminBackupVerifyRestore` 用隔离 schema 3 数据走 CLI，将同套归档用一次性 RSA 接收证书与 AES-256-GCM 加密、复制到分离目录、解密、核验并恢复；篡改密文被拒绝。API 测试另外复开恢复目录，旧 epoch 得到 409，新 epoch 恢复完全相同的测试正文与图片。演练不读取生产数据、密钥或备份，也未验证真正远端传输及生产恢复时限。

## 正式启用前的门槛

按[附件生命周期](../spec/attachment-lifecycle.md)完成 schema 2→3 正式迁移入口、接受正文写入时的权威引用维护、独立鉴权/同步/迁移评审、反向代理及 HTTP 限制、成套异地备份部署和停写窗口演练。确认 schema 2 备份可恢复，同时保留第一套可验证 schema 3 归档。只有维护者明确放行后才做实际切换与单独的上传放量；GC 保持关闭。不能用旧二进制打开 schema 3 来回滚。
