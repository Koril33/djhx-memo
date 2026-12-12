# 自动发行与部署可行性验证

日期：2026-12-05（Asia/Shanghai）。设计见[完整规范](../../spec/automated-release-deployment.md)。本文只记录实际事实及限制，不把未来生产实现写成已完成。

## 1. 合并、分支与授权

- Gitea PR #69 已合并，`origin/main=e3522b41f4c5a4fe592264209eb5eebca3bec4df` 包含版本治理最终提交 `25c0db7`；研究分支 `codex/release-automation-research` 从该main建立。
- 检查时GitHub main仍为 `2dce52882e3359d1a8405c1dff76f60babd03a3b`，尚未同步上述合并。没有在研究中推送main或创建正式tag；发行CLI必须先核对并同步审核后的main，不能只相信本地分支名。
- 维护者授权连接 `memo.djhx.site` 和GitHub验证可行性，账户为koril。既有本机密码仅经SSH stdin交给sudo，不输出、不进入GitHub、不入库。GitHub API确认仓库管理和workflow权限可用。
- 最初一轮传输中断后，恢复检查确认只有本地库存脚本/清单，没有残留服务器探针或GitHub临时Environment，再开始本次实测。

## 2. 服务器只读盘点

| 项目 | 观察结果 |
|---|---|
| 系统 | Debian12、x86_64、Python3.11.2、OpenSSH9.2、systemd252 |
| koril | UID1000，属于sudo组；既有SSH密钥登录成功，`sudo -n -l`要求密码；使用维护者指定私有凭据后的root探测UID为0 |
| Go | djhx-memo.service active，运行账户djhx-memo，程序/usr/local/bin/memo-server |
| 当前程序身份 | `djhx-memo-server 0.1.11 (378c268f050c120f56c8acbbeb9b9ad5b16d9f9e)`；SHA-256 `118f38c1327a613800114cdd4c68e06a76f83ba70df9e16698711c79c05a005a` |
| 数据与图片 | /var/lib/djhx-memo/db/memo.db，schema8；独立runtime/epoch；attachments存在且私有 |
| Web | 运行参数指向/var/lib/djhx-memo/web，当前为实体目录 |
| 官网 | /var/www/memo.djhx.site是版本目录链接 |
| 持久镜像与feed | 实际路径是/var/www/memo.djhx.site-downloads及/var/www/memo.djhx.site-updates，不能用未经核实的通用目录名替代 |
| 备份 | djhx-memo-paired-backup.timer active/enabled；root拥有的paired-backup脚本及公钥加密收件证书存在 |
| 工具及空间 | python3/systemd-run/flock/nginx/visudo/openssl/tar/curl/sudo均存在；观察时根分区约29GB可用，发版仍须实时检查空间 |
| 健康与feed | 本机/公网healthz均200；当前签名目录sequence为25 |

只读取数据库schema与元信息，不读取笔记、密码、邀请码或token；不将完整生产参数允许列表输出。生产参数确实包含快照、附件及Web配置，不能用仓库基础service示例直接覆盖。

## 3. 临时安全设施

仅用于本次验证的标识为 `20261205-5a1610e8`：

- 生成限时两小时的专用SSH钥，固定此前已经可信的服务器主机公钥；authorized_keys使用restrict、expiry-time及root拥有的forced-command脚本。
- 仅增加 `status`、`exercise` 两条固定root探针的临时NOPASSWD规则，visudo检查通过。它们只能操作固定沙箱，不提供任意shell或生产部署命令；上传固定位置且限制1MiB。
- 沙箱路径 `/var/lib/djhx-release-probe-20261205-5a1610e8`；瞬时systemd单元同标识，运行账户djhx-memo，监听127.0.0.1随机空闲端口。单元通过InaccessiblePaths隐藏整个生产应用数据目录。
- 使用当前线上二进制的复制件、全新空数据库及图片根；复制公钥加密证书，不复制生产数据库、笔记、token或解密私钥。
- 临时GitHub Environment仅允许专门探针分支，只有探针私钥和known_hosts；正式Secrets未读取或修改。该Environment不代表正式production已配置。

## 4. GitHub到服务器的实际验证

探针使用现有release.yml路径在专用临时分支调度，内容仅是隔离可行性测试；没有执行正式发布工作流。运行记录：[run 47446753333](https://github.com/Koril33/djhx-memo/actions/runs/47446753333)。

| 尝试 | 结果 | 事实 |
|---|---|---|
| attempt1 | failure | GitHub→SSH、固定免密root入口及上传校验均通过；沙箱服务因附件目录没有显式账号范围而启动失败 |
| attempt2 | success | 只给空白沙箱补充all范围后，备份、失败注入、回退、重试、拒绝越权全部通过；未改生产账号范围 |

第二次日志UTC为2026-12-04 23:30，本地时间为2026-12-05 07:30。实际结果：

- GitHub runner固定主机校验后以koril登录，限定sudo入口返回euid=0，生产服务保持active。
- 上传262144字节，远端大小和SHA-256相同，摘要 `8a39d2abd3999ab73c34db2476849cddf303ce389b35826850f9a700589b4a90`。
- 隔离程序身份为线上0.1.11复制件，数据库初始化schema8，healthz为200；并非将0.2.15候选替换到生产。
- 停止沙箱后，以明确的sandbox ROOT/BIN/EXPORT/RECIPIENT参数复用现有paired-backup实现，GC强制关闭，备份与归档验证及公钥加密命令退出0。
- 产生daily/weekly两个CMS名称，可能是同一加密文件的硬链接，不代表两套独立恢复点。未使用外部解密私钥验证解密恢复。
- 切换到沙箱故障程序，观察启动失败；失败窗口内沙箱数据库文件摘要未变，回切兼容程序后healthz恢复200。此项只覆盖同schema回退，不覆盖真实schema迁移。
- 相同exercise重试返回idempotent=true；未知SSH命令退出64；TCP直连转发被administratively prohibited拒绝。

## 4.1 GitHub编排与draft API补测

[run 47448340523](https://github.com/Koril33/djhx-memo/actions/runs/47448340523) 的 reusable/check 与 draft-api 两个job均success，探针源码为 `0acb8282ecf5598e7287219c78c5c9b98f7b83e8`，工作流另经actionlint1.7.12静态检查通过。实际证明：

- 同仓库workflow_call可以从测试分支调用同提交子工作流，并传递输入及输出身份；无需先把新子工作流合并默认分支。
- 由维护者预建非v前缀临时tag后，job使用最小contents:write的GITHUB_TOKEN创建私有draft、上传无敏感内容JSON、通过认证下载并逐字节比较，isDraft始终为true。
- 重复上传同名附件且未指定clobber时被拒绝，没有覆盖原文件。
- always收尾删除draft；随后由本地授权账户删除临时tag和临时分支。API确认draft为404，探针Release列表为空，未公开任何Release。未测试draft转公开，避免触发真实下游发布行为。

## 5. 并发能力与工具兼容

探针工作流含 `concurrency.queue: max`，GitHub接收并执行，两次attempt都越过语法校验。它证明当前平台支持该字段，不等于多发行排队/排序已做压力验收。

本机固定工具actionlint1.7.12却报告queue为unexpected key，属于工具语法模型与平台功能不一致；没有通过宽泛屏蔽该告警声称静态通过。正式工作流采用该字段前须解决工具兼容并重新验证，或另行明确可测试的串行策略。

规范因此选择首版“一笔未完成发行＋显式BUSY＋服务器租约”，不依赖queue字段；多发行排队作为后续扩展。这仍允许频繁顺序发版，避免把平台排队特性和工具升级变成首版前提。

参考依据：[GitHub并发队列](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)、[GITHUB_TOKEN触发限制](https://docs.github.com/en/actions/concepts/security/github_token)、[可复用工作流](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows)、[OpenSSH公钥限制](https://man.openbsd.org/OpenBSD-7.2/sshd.8)。设计实施仍以实际运行和固定工具检查为准。

## 6. 非预期问题与处置

1. 研究开始发现GitHub main未同步Gitea已合并main；记录差异，未擅自发布或改变默认分支。
2. 本地临时探针生成脚手架存在换行转义错误；修复前先按原authorized_keys摘要定位原始前缀，拒绝了不符合预期的后缀操作，未覆盖既有密钥。修正临时规则和行尾后本地受限登录通过。该私有实验脚手架未作为生产实现交付。
3. actionlint不认识GitHub已支持的queue字段，按第5节保留为正式实施需解决的问题。
4. attempt1缺少附件账号范围，日志为“attachment serving requires an absolute private directory and explicit account scope”；只修改空白沙箱参数后重跑成功。正式方案明确要求保留线上配置。
5. 先前会话的传输中断不计测试失败或成功；恢复后重新核实状态再继续，没有重复安装或执行生产切换。

## 7. 清理与生产前后比较

本轮测试结束后，实际清理结果：

- 移除探针authorized_keys条目，文件字节摘要恢复到测试前；/etc/sudoers主文件摘要未变，临时fragment删除后visudo校验通过。
- 停止并清理瞬时单元，删除唯一且经过绝对路径核对的沙箱；没有清理生产目录、旧安装包或备份。
- 删除临时GitHub Environment及其Secrets、GitHub探针分支和本机探针私钥。GitHub Environment列表恢复为空；原正式Secrets未改动，run日志保留作证据。
- 比较测试前后：生产PID、二进制身份/摘要、参数指纹、epoch摘要、schema、feed字节/sequence、官网/Web首页摘要和备份timer状态均相同；本机/公网healthz均200。
- 未对生产数据库做内容摘要比较或导出；在线业务数据可以自然变化，不能据这些探测宣称整库字节未变。也未做逐请求可用性监控。

## 8. 可行性结论与未验收项

已实证GitHub托管runner可以通过现有网络连接memo.djhx.site，koril可以在不向CI提供密码的情况下调用root拥有的受限入口；现有服务器支持沙箱systemd部署、成套加密备份和同schema失败回退。完整设计具有实施基础。

正式root控制器、永久受限部署钥、生产Environment、不可变部署清单、持久租约/序号预留及发布CLI仍未实施。未公开测试Release，未改线上Go/Web、Nginx或current；draft自动公开及其后续整链、正式站点/镜像推广、首次Web目录转换、真实迁移/解密恢复和多发行并发仍须按spec验收。不能把本次成功描述为“生产全自动发布已完成”。
