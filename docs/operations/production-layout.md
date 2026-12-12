# 生产实例部署布局

| 项目 | 正式实例约定 |
|---|---|
| 域名 / SSH账户 | `memo.djhx.site` / `koril`，SSH端口22；主机公钥必须预先可信固定 |
| Go systemd单元 / 运行账户 | `djhx-memo.service` / `djhx-memo` |
| Go稳定入口 | `/usr/local/bin/memo-server` |
| 生产数据 / epoch / 图片 | `/var/lib/djhx-memo/db/memo.db`、`/var/lib/djhx-memo/runtime/epoch`、`/var/lib/djhx-memo/attachments` |
| Web稳定入口 | `/var/lib/djhx-memo/web`，由现有Go参数 `--web-dir` 指向 |
| 官网 / 不可变安装包 / 更新目录 | `/var/www/memo.djhx.site`、`/var/www/memo.djhx.site-downloads`、`/var/www/memo.djhx.site-updates` |
| 发布协调锁 | 复用 `/var/www/.djhx-memo-deploy.lock`，覆盖官网、目录和服务升级操作 |

## 部署设施

- `config/deploy-production.json`：仓库内非敏感实例入口，只包含目标域名、koril账户、端口和固定远程协议入口，不复制应用发行版本或数据库 schema。
- `/etc/djhx-memo-deploy/production.json`：root拥有的实际路径和服务策略，不接受CI临时指定数据库、WWW根目录、systemd单元或任意可执行命令。
- `/usr/local/libexec/djhx-memo-deploy-ssh` 为受限 SSH 入口，`/usr/local/libexec/djhx-memo-deploy-controller` 为控制器，`/usr/local/libexec/djhx-memo-deploy-backup-guard` 协调定时备份。
- `/usr/local/lib/djhx-memo-deploy/` 存放控制器模块、工具和目录验证器。入口及依赖均由 root 拥有，普通账号不可修改。不得从上传暂存区导入 Python 模块或执行上传的部署脚本。路径见[安装脚本](../../scripts/deploy/install.py)和[实例配置示例](../../scripts/deploy/production.example.json)。
- `/var/lib/djhx-memo-deploy/`：root私有的状态账本、租约和独立恢复点；与应用数据库分离，不增加应用schema迁移。
- `/opt/djhx-memo/releases/<release-id>/`：root管理的不可变程序、Web和站点材料。`release-id`由稳定版本和完整提交绑定，不使用客户端时间判断先后。


操作顺序见[生产发行](../production-release.md)。
