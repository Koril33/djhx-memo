# 生产发行操作

服务账户、固定目录和锁的位置见[生产实例布局](operations/production-layout.md)。

行为以[自动发行与部署规范](../spec/automated-release-deployment.md)为准。日常入口读取[公开实例配置](../config/deploy-production.json)，不再要求每次填写域名、WWW目录或sudo密码。

## 正常发行

正式发行前核对生产机的控制器、清单校验模块、传输模块和离线目录验证器。若需更新，维护者审阅并合并后从同一提交准备工具，按下方安装流程核对摘要，再执行正式发布。控制器须能识别包含 CLI 的完整清单并按契约恢复旧格式的发行。

先审阅并合并本轮workflow、规范和源码到Gitea main，然后在干净的本地main执行：

```sh
git switch main
git pull --ff-only origin main
python scripts/release.py publish --dry-run
python scripts/release.py publish
```

版本准备仍用 `scripts/manage-version.py set`；发行入口不会替你改版本、提交或合并。当前源码若已准备好目标版本及Android code，不要再递增一次。dry-run只检查；publish同步审核后的main和本次tag到GitHub，等待构建、Go/Web部署、正式Release及官网/current推广完成。`--no-wait`仅表示已调度，不能作为部署成功证据。

初次发行会在维护窗口把既有Web实体目录保留为 `web.pre-automation-<release-id>`，再切换到版本链接；Go参数、epoch、附件范围及数据库保留。后续同schema发行自动执行。schema 变化在停服前要求专项评审与本机授权。发布命令和 CI 不能批准迁移。

## 本机网络与代理

脚本调用的gh进程继承当前终端环境，不另设 `--proxy` 参数。Git Bash可为当前终端设置HTTP代理，再用只读请求检查GitHub连接：

```sh
export HTTPS_PROXY=http://127.0.0.1:7897
export HTTP_PROXY=http://127.0.0.1:7897
gh api repos/Koril33/djhx-memo --jq .full_name
```

只对一条命令生效也可以写 `HTTPS_PROXY=http://127.0.0.1:7897 gh api repos/Koril33/djhx-memo --jq .full_name`。HTTPS_PROXY指定HTTPS请求使用的代理，代理本身可以监听HTTP；参见[gh维护者说明](https://github.com/cli/cli/issues/2037)。这些变量也适用于Git的HTTP(S)传输，见[Git文档](https://git-scm.com/docs/git-config#Documentation/git-config.txt-httpproxy)；当前仓库的GitHub remote和服务器部署使用SSH，不由这些变量配置SSH代理。

本机代理设置不会传入GitHub托管runner。CI里的127.0.0.1指向runner自身，不能用本机7897代理解决CI内部依赖或流程错误。

`WORKFLOW_FAILED_QUERY_STATUS` 表示 GitHub 已返回 completed 且结果非 success，需检查失败 job。预检、等待和恢复阶段的 `gh run list/view` 查询最多尝试 3 次（含首次），每次限时 30 秒。持续超时、命令失败或返回无效状态时报告 `STATUS_QUERY_UNAVAILABLE_QUERY_STATUS`（退出码 5）。先查看工作流链接和服务器账本，确认任务已停止后再决定是否恢复。脚本只重试状态读取。

下一次正式发行前，按下文部署工具安装流程一同更新控制器、`deploy/http.py` 及安装摘要。单个 worker 内的制品下载支持 4 MiB 分段、截断续传和整包摘要检查。网络过慢仍可能超过等待器 40 分钟或 worker 60 分钟上限。等待器退出后先查询 `busy` 和实际任务状态。跨 worker 恢复会重新校验整个阶段。

## 查询与恢复

`release-id`为 `v版本-完整40位提交`。运行结果包含GitHub URL和服务器阶段。

```sh
python scripts/release.py status --release vX.Y.Z-FULL_COMMIT
python scripts/release.py resume --release vX.Y.Z-FULL_COMMIT
```

resume核对既有tag身份。已有deployment-manifest时，即使服务器还没有账本，也直接恢复部署；它要求本地干净main与Gitea main一致，自动把审阅后的main快进同步到GitHub，再调用main上的修正部署流程。产品版本、原构建source_run、安装包及Go/Web仍绑定原tag；官网和签名工具也从原产品源码构建。没有manifest时才重跑原构建run中的失败任务。已有账本会先检查中断worker并复用冻结部署包。

不得删除/覆盖Release附件或移动tag来强行重试。若曾同schema回退、状态冲突或原制品丢失，入口会停止，需先检查恢复点与服务器账本。恢复编排和原产品的两个commit分别记录，不能把新main的产品代码伪装成旧发行。

对于已经建好草稿、因旧工作流Python顺序错误中止的首次发行，审阅合并恢复修复后运行：

```sh
git switch main
git pull --ff-only origin main
python scripts/release.py resume --release v0.2.15-5a78d87785d1653edc2f737ccdd38544ebb8fa56
```

此命令不再运行publish、不增加Android code、不重新构建四端。它继续完成目录签名、Go/Web部署、公开Release及官网/current推广，默认等待COMPLETE。

签名后尚未形成持久部署包就中断时，下一轮废弃旧预留序号，再分配新序号。如果 GitHub 留下空的 `starter` 部署包，恢复流程会复核同一份清单、未公开草稿和处于 `RESERVED` 的空闲租约。确认没有固定部署包摘要，并取得更大的序号后，才按原有资产 ID 补传。已冻结包中的签名字节保持原样；过期目录会被校验器拒绝，不能重新签名覆盖同名包。

## 跨 schema 发行

1. 先独立审阅增量 SQL、旧版数据与鉴权边界、控制器、配对恢复和失败处置。准备旧版及候选 Linux 服务程序。在隔离 Ubuntu 上以普通用户执行 `python3 scripts/tests/run-schema-upgrade.py --previous "$OLD_BIN" --candidate "$NEW_BIN"`。此脚本固定演练 0.3.6 到 0.3.7，不接触线上文件。另跑 `python3 -m unittest discover -s scripts/tests`。核对恢复密钥在服务器外可用，并为维护窗口保留恢复时间。
2. 在经审阅合并的 main 上更新生产部署工具并核对摘要。首次执行 `publish` 仍需生成固定标签与发行草稿。未取得本机许可时，控制器会在预留、停服和公开之前返回 `MIGRATION_APPROVAL_REQUIRED`。确认构建和草稿完成，逐项检查本次原始 `deployment-manifest.json` 的标签、完整提交、原构建 run、制品摘要、协议及本地 SQL 校验和。核对生产机当前服务程序和旧版发行包二进制一致。此次授权仅限审核过的一份清单。
3. 在主机上由 root 执行以下命令。`RELEASE` 为 `v版本-完整提交`，`FILE_SHA` 为原清单文件的 SHA-256，含结尾换行。`OLD_SHA` 为上一步核验的旧程序摘要。数字 8 和 10 仅适用于这次升级。许可有效期 1 至 24 小时，默认 2 小时。不得向受限 SSH 账户或工作流开放此操作。

```sh
python3 -I /usr/local/lib/djhx-memo-deploy/deploy/migration.py authorize \
  --release "$RELEASE" --manifest-file-sha256 "$FILE_SHA" \
  --from-schema 8 --to-schema 10 --binary-sha256 "$OLD_SHA" --hours 2 \
  < deployment-manifest.json
```

4. 在干净的本地主线执行 `python scripts/release.py resume --release "$RELEASE"`，保持原标签和制品。停服后重新创建并核对配对恢复点，启动候选时才由新程序迁移。旧程序未切换时，持锁的管理员可移走 `state_root/migrations/<RELEASE>.json` 撤销许可，或重复本机授权为同一发行续期。保留 `.issued` 和 `.consumed` 记录。禁止直接修改部署账本、迁移表或切回旧程序。
5. 出现 `MIGRATION_RECOVERY_REQUIRED`，或在 `SWITCH_STARTED` 后意外退出（含许可尚未改名的中断）时，先核查 worker、进程、维护标志与备份代次，阻断外部写入。停止普通重试。保全现有数据库、对象、旧程序和两套加密恢复材料，确认是否存在新写入。需要旧版恢复时按[成套恢复规程](operations/image-attachments-offline-operations.md)在新隔离位置验证旧程序、完整快照和新 epoch，核对新旧差异，不直接覆盖活动库。部分迁移、使用旧版恢复和有增量写入的情况都需针对现场重新评审。
6. 若已核实并修复到本次完整目标，先确认实际运行程序、Web、迁移摘要、epoch 与配置均匹配，且恢复点完整、worker 结束并完成中断核对。由主机管理员以相同清单执行 `python3 -I /usr/local/lib/djhx-memo-deploy/deploy/migration.py confirm-forward --release "$RELEASE" --manifest-file-sha256 "$FILE_SHA" < deployment-manifest.json`，成功后再执行 `resume`。此命令只接受已健康运行的目标，不启动服务、不恢复库、不直接公开版本。

## 一次性设施与维护

服务器安装入口为[install.py](../scripts/deploy/install.py)，须由维护者使用已审阅源码和核验摘要的Linux验证器以root安装。配置示例仅供首次生成，重装不覆盖现有 `/etc/djhx-memo-deploy/production.json`。控制器、依赖、固定sudoers规则及备份ExecCondition均由root持有；普通上传文件不会作为root脚本执行。

生产SSH私钥和固定主机公钥放在GitHub `production` Environment的 `DJHX_DEPLOY_SSH_KEY`、`DJHX_DEPLOY_KNOWN_HOSTS`。环境只允许正式发行tag及精确main分支的显式恢复流程；构建测试分支没有生产钥。维护者工作站的同一受限钥位于Git忽略的 `.local/production-deploy/id_ed25519`，主机公钥位于同目录 `known_hosts`。换工作站需安全安装受限钥或设置 `DJHX_DEPLOY_KEY_FILE`、`DJHX_DEPLOY_KNOWN_HOSTS_FILE`；不能关闭主机校验。

root私有账本/恢复点在 `/var/lib/djhx-memo-deploy`；安装摘要在 `/etc/djhx-memo-deploy/installed-hashes.json`。升级前生成本次发行独立的配对备份与加密运行配置，备份私钥不进入CI。定时备份只在部署维护窗口与共享锁阻止其并发，构建期间继续正常运行。

Nginx代理临时目录的属主必须与实际worker账户一致；本实例为www-data（UID33），`/var/lib/nginx/proxy`保持0700。仅检查healthz或小文件不能证明大资源可完整传输；初始化/维护后须完整下载真实JS/CSS并比对摘要，覆盖落盘缓冲。相关故障及回退确认见[实施记录](verification/release-automation-validation.md)。同schema回退后不要直接清标记重试，先验证原因已修复、旧程序/参数/epoch、迁移前缀及保留恢复点，再记录人工确认；下一轮必须新建备份代次。

旧 `deploy-website.sh` 不再作为正常生产推广入口，`catalog`工作流只读检查附件。紧急人工维护前先查询账本，避免绕过租约修改线上指针。不要自动清理历史catalog、制品、旧程序或恢复点。
