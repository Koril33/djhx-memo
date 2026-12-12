# 自动发行与服务端部署

## 1. 状态、目标与适用范围

本文是生产自动化的实现契约。环境可行性见[前期记录](../docs/release-automation-feasibility.md)，日常命令与设施见[生产发行操作](../docs/production-release.md)。实施测试、实际安装和首次正式发行分别记录，不以沙箱通过替代正式Release、生产切换或真实客户端覆盖升级验收。

目标：维护者完成源码审阅合并后，用一次明确的发行操作完成桌面、Android、Web、mxm、core 和 Go 服务端的发行检查、制品签名、正式 Release、Go/Web 部署和官网下载推广；日常不再手动公开 draft、设置部署环境变量或输入 sudo 密码。沿用[统一发行版本](release-versioning.md)，协议、API、本机/服务端 schema 和更新目录序号仍独立。

不因推送普通开发分支、PR 或 main 而部署生产；不移动既有 tag，不覆盖不同摘要的既有制品，不自动恢复旧数据库，不修改 Android 原证书、更新信任根或账号功能范围。每次发行的产品源码仍使用一个固定提交；恢复可以使用已审阅main中的较新部署编排，必须分别记录automation commit和原产品commit，不能把main产品内容混入旧发行。

## 2. 实例与配置所有权

| 项目 | 正式实例约定 |
|---|---|
| 域名 / SSH账户 | `memo.djhx.site` / `koril`，SSH端口22；主机公钥必须预先可信固定 |
| Go systemd单元 / 运行账户 | `djhx-memo.service` / `djhx-memo` |
| Go稳定入口 | `/usr/local/bin/memo-server` |
| 生产数据 / epoch / 图片 | `/var/lib/djhx-memo/db/memo.db`、`/var/lib/djhx-memo/runtime/epoch`、`/var/lib/djhx-memo/attachments` |
| Web稳定入口 | `/var/lib/djhx-memo/web`，由现有Go参数 `--web-dir` 指向 |
| 官网 / 不可变安装包 / 更新目录 | `/var/www/memo.djhx.site`、`/var/www/memo.djhx.site-downloads`、`/var/www/memo.djhx.site-updates` |
| 发布协调锁 | 复用 `/var/www/.djhx-memo-deploy.lock`，覆盖官网、目录和服务升级操作 |

上表的既有路径已核实；部署设施如下：

- `config/deploy-production.json`：仓库内非敏感实例入口，只包含目标域名、koril账户、端口和固定远程协议入口，不复制应用发行版本或数据库 schema。
- `/etc/djhx-memo-deploy/production.json`：root拥有的实际路径和服务策略，不接受CI临时指定数据库、WWW根目录、systemd单元或任意可执行命令。
- `/usr/local/libexec/djhx-memo-deploy` 及其依赖：root拥有、普通账户不可修改的控制器；不得从staging导入Python模块或执行上传的部署脚本。
- `/var/lib/djhx-memo-deploy/`：root私有的状态账本、租约和独立恢复点；与应用数据库分离，不增加应用schema迁移。
- `/opt/djhx-memo/releases/<release-id>/`：root管理的不可变程序、Web和站点材料。`release-id`由稳定版本和完整提交绑定，不使用客户端时间判断先后。

生产参数在服务器保留。不得用发行包内示例service覆盖现有单元/drop-in；快照资格、图片允许范围、上传、分享、Web来源、代理等参数须逐项保留，并比较部署前后指纹。账号范围不输出到公开日志。

## 3. 唯一日常入口与发布权限

日常入口为 `python scripts/release.py publish`、`status`、`resume`，用法见[操作文档](../docs/production-release.md)。

### 0.3.3 起的发行附件与中断恢复

- 签发 CLI 前，两端分别运行 CLI 回归。对同一产品提交和原始 Actions run，首次成功准备的整套草稿附件只冻结一次。两个平台归档、独立制品签名、`mxm-current.json`、`install.sh`、`install.ps1` 和 `SHA256SUMS` 在恢复时沿用冻结字节。发布页的校验清单覆盖安装脚本和目录。
- CLI 目录使用同一 `release.yml` 的递增运行编号，每次签发的序号为 `GITHUB_RUN_NUMBER × 65536 + GITHUB_RUN_ATTEMPT`。运行编号取 1 到 2⁴⁸−1，尝试编号取 1 到 65535，超出任一范围即停止签发。若签发后、冻结前中断，原 run 在查明确无冻结制品且无草稿后，使用下次尝试的更高序号重新签发。冻结成功后即按原制品 ID 恢复，任何重跑都沿用首次冻结的目录。替换或重置该工作流前须保留历史序号高水位，计入冻结前中断的尝试。新工作流首次签发的序号必须严格高于该值。[GitHub Actions 变量](https://docs.github.com/en/actions/reference/workflows-and-actions/variables)
- 上传草稿时先逐个核对制品，再上传 `deployment-manifest.json` 作为附件齐备的标记。若标记尚未写入，原 run 可以继续补传缺件。已有同名附件须与冻结字节一致。上传失败留下的零字节 `starter` 可在核对原草稿和数值资产 ID 后补传；已固定的附件及完整标记均不得替换。已有草稿却无法取得冻结制品、GitHub 查询失败或附件摘要冲突时停止恢复。
- 从 0.3.3 起，部署清单将六个既有产品附件、DEB 别名、七个 CLI 附件以及 `SHA256SUMS` 的大小和 SHA-256 绑定到发行身份。恢复时及公开前核对 GitHub 草稿，公开后按清单核对可下载的文件，全部通过后方可继续推广。CLI 使用 GitHub Release 分发。官网镜像继续维护约定的原生客户端下载。
- 公开前重新读取草稿，核实附件恰为清单中的 15 个文件、部署清单和该发行的冻结部署包。公开后通过匿名 API 复核附件集合，并按 SHA-256 验证 15 个文件。额外附件、草稿身份变化或缺失附件都会中止推广。
- 尚未公开的发行在申请生产租约前和公开前，都使用原 tag 的离线验证器按当时的时间复验 CLI 目录及两个归档。遇到 `FROZEN_CLI_CATALOG_EXPIRED` 时保留原记录，另备新版本。已公开发行的历史状态可以继续查询。
- 旧 tag 恢复仍按签发时的六项部署清单验证。原生客户端目录沿用服务器租约序号；CLI 使用独立身份及序号，两种目录分别校验。

### 维护者操作

1. `publish`读取统一来源，要求工作区干净、版本副本一致、源码已审阅合并至Gitea main。同步审核后的main及本次指定tag到GitHub，校验两端tag/提交相同；不批量推送私人分支。
2. tag必须为 `v<version>`，对应提交必须在审核后的main上，且版本/code均高于上一正式发行。创建者须有发行权限；已有tag不同提交直接失败。
3. 推送tag是本次正式发行与部署的明确意图；普通workflow_dispatch默认为只构建。生产重试只能指定已核验的release-id/源run，不接受任意分支部署。
4. `status`返回各阶段实际结果；`resume`只能复用同一批已核验制品和签名，从账本中断点恢复。已有deployment-manifest即进入部署恢复，不要求服务器已有租约；只有尚无manifest时才重跑原构建失败job。它不自动合并、不改版本、不以重新构建覆盖原附件。
5. 流水线修改须先由维护者审阅后再用于正式tag。生产自动化启用后的日常同schema发行不再重复要求网页确认；涉及迁移的额外授权见第8节。

CLI契约：`publish [--dry-run] [--no-wait]` 默认跟进到完成或明确阻塞；dry-run只读显示目标和检查结果，不推送、不创建tag/Release、不申请写租约。`status --release ID`只读；`resume --release ID`恢复同一身份，不允许传入另一份产品源码或隐式批准迁移。已有manifest时，要求干净本地main与Gitea main一致，只快进同步到GitHub，显式dispatch main上的production-release。已有账本先reconcile；按新run ID、automation SHA与事件跟进，最终查询原release-id的COMPLETE。无manifest时保留原失败构建重跑及attempt识别。默认publish/resume达到COMPLETE才返回0；dry-run/status返回0表示只读动作成功，no-wait返回0仅表示调度成功且必须明确输出尚未完成及run URL。其他返回码为：1操作失败，2输入/前置检查失败，3 BUSY，4需要迁移授权，5状态未知/部分完成需reconcile。

## 4. GitHub编排与凭据

本机预检、等待和恢复中的 `gh run list/view` 只读查询每次最多尝试 3 次（含首次），每次超时 30 秒。命令失败、超时、响应无法解码、字段缺失或类型无效时，分别等待 1 秒、2 秒后重试。持续失败按状态未知返回 5，保留远端任务。只有读取到工作流已完成且结果非成功时，才报告工作流失败。派发、重跑、tag 推送、公开和部署写操作均不适用此重试。

- 发行主工作流直接编排jobs或调用同提交的 `workflow_call` 子工作流。不得依赖用 `GITHUB_TOKEN` 公开Release后必然触发 `release: published`；该事件链通常不会产生另一轮workflow。无需仅为串联工作流增加个人PAT。
- 构建、包签名、更新目录签名沿用既有分离的Secrets。新增production Environment的专用部署SSH密钥；不把koril登录密码、sudo密码、备份解密私钥放入CI。
- SSH必须固定主机公钥、BatchMode、连接及失联超时；禁止关闭主机校验。部署密钥对应koril，但使用 `restrict` 和root拥有的forced-command入口，只允许本协议操作，拒绝任意shell、SCP/SFTP通用命令、PTY和转发。
- root操作只经 `sudo -n` 调用固定控制器的列举操作；参数/JSON有长度和字段白名单。不得授予免密 `bash`、任意Python脚本、任意systemctl或执行staging脚本的权限。现有人工维护钥及sudo能力不因自动化被删除。
- production凭据仅供已审核main上的发行tag或限定的resume使用。隔离演练使用单独Environment/密钥/目录，不能借构建分支获取正式部署权限。

恢复编排的额外边界：production Environment仅允许`v*`tag与精确main分支。工作流先以contents:read运行source-check，验证tag格式、产品提交在GitHub main历史，以及指定原run确为release.yml中相同产品提交的push构建；产品版本检查也在无Environment的job中执行。CLI从原manifest提供source_run，自动tag调用则使用原github.run_id。草稿manifest需要推送权限才能读取，因此在deploy现有contents:write权限下、安装SSH钥之前单独认证其tag/commit/source_run与预检输出完全相同，不提升只读演练权限。

非演练编排只能来自对应tag或main的显式workflow_dispatch，普通branch被拒绝。verify_only分支演练只运行source-check，deploy job无条件跳过且不取得production Environment。普通main push仍不触发部署。CLI还传入预期automation SHA和唯一request_id：main在调度时前进则预检明确失败，终端按nonce定位对应run并给出真实失败链接，不误跟同main提交上的其他发行/演练。

生产job按source-check固定的两个SHA分别checkout：automation目录仅运行部署编排，release-source目录用于迁移事实、目录构建器/签名验证器、官网构建和原产品版本检查；Go/Web/原生包继续取原Release附件。旧manifest不追加automation字段或重新上传；完成摘要分别记录两个commit。用户需先审阅恢复workflow变更再执行resume。

远程协议分为固定 `status`、受限 `upload` 和 `request` 三种入口；不提供任意路径下载或通用shell。upload仅接收本发行固定的bundle.tar.gz、声明尺寸及摘要，写入指定staging，不能执行文件。request操作白名单为reserve、prepare、upgrade-service、verify-service、confirm-public-release、promote-mirror、promote-site、commit-feed、finish、reconcile。verify-service不推进phase，每次公开前重新核实Go/Web及catalog，防止resume把历史SERVICE_READY误当成此刻健康。操作名不拼进shell。

写请求必须携带release-id、tag、完整commit、源run、部署清单摘要及expected-phase；控制器对状态作比较后更新。相同身份且该步骤已完成则返回already-completed，身份/摘要冲突则拒绝。status和控制请求只返回一份有界JSON，包含实际phase、各组件身份、可否重试和错误类别，不返回日志正文或凭据。sudo需要密码、租约冲突、未知操作和网络失联均必须明确失败，不能挂起等待输入。

## 5. 制品与部署清单

构建阶段检查统一版本并运行回归。每个发行附件都关联同一版本、完整提交和原构建 run，同时记录文件名、大小和 SHA-256。分别核对 Windows 安装包签名、APK 包名和 versionCode 及原证书、DEB/PE 版本、Go 版本输出和 Web 的 `release.json`。自 0.3.3 起，还须验证 mxm 的 Windows、Linux 归档及其独立签名目录，见第 3 节。

自动生成的部署清单包含上述身份、协议支持范围及Go按顺序的迁移校验值。目标schema由源码migrationNames顺序列表长度得到；更新器能力由同包签名catalog携带。首版不提供远程迁移批准字段，只接受同schema且完整迁移前缀一致的发布。schema信息不在release.json再手写；只有schema数字相等不足以证明兼容。

包的来源授权由受保护CI、固定源码身份和受限SSH通道建立；Windows/Android更新目录继续执行既有密码学验证，SHA清单不替代签名。不得假设既有catalog已经覆盖Go/Web签名，它当前并不承担该职责。

相同release-id/同名文件同摘要可以复用；不同摘要直接拒绝。Release创建/上传失败时，只补充缺失的同批文件；不默认使用 `--clobber`。恢复所需artifact已过期且无法取得原始文件时，报告不可恢复，准备新发行。

## 6. 一次性引导

1. 核实并保存生产service/drop-in、参数指纹、程序身份、数据和备份状态、Nginx路由、目录归属及SSH主机公钥。
2. 安装root拥有的入口、控制器、路径配置、账本目录及精确sudoers规则，执行visudo校验。安装专用forced-command公钥；私钥仅进入production Environment，完成非交互和拒绝越权测试。
3. 官网继续沿用现有原子链接和持久feed。当前Web路径是实体目录，首次变为版本链接须在维护窗口保留原目录、建立bootstrap版本、校验内容并切换；不能在普通发版时偷偷转换。
4. Go稳定入口可以保留常规文件：新文件放同目录临时名，校验并fsync后原子替换，保存可回退旧副本；不要求顺带改service入口。
5. 配对备份timer当前自带停服/重启逻辑。启用自动部署前，备份和升级必须使用一致的互斥/租约规则，由部署控制器统一承担停服和恢复责任；旧交互部署脚本退出正常生产推广入口，紧急维护也须先查询/接管租约。
6. 先完成隔离验收和专用入口安装，再在维护者观察下执行一次真实发行；前期临时探针不算生产安装证据。维护者工作站可保存Git忽略的同一受限钥，用于查询/恢复；凭据不入仓库。

## 7. 完整状态机与推广顺序

| 状态 | 必须完成的动作 / 可见性 |
|---|---|
| BUILT | 全部检查、签名和包内核验通过，生成不可变部署清单 |
| DRAFT_READY | 建立内部draft并上传同批材料；用户不需要操作draft |
| RESERVED | 取得生产租约，在服务器账本预留新目录序号和本次身份 |
| STAGED | 上传私有staging，核对材料、权限、空间和迁移前缀；未改线上入口 |
| CATALOG_READY | 按预留序号生成并验证目录，冻结原始签名字节及摘要，准备官网/镜像材料 |
| BACKED_UP | 协调timer、停止服务，完成独立的本次发行恢复点并验证 |
| SERVICE_READY | 原子安装Go/Web，启动服务，验证版本、schema、健康及保留配置 |
| RELEASE_PUBLIC | CI自动将内部draft公开；核对GitHub公开文件可下载且摘要一致 |
| MIRROR_READY | 发布不可变镜像文件，公网完整下载/摘要检查通过 |
| SITE_READY | 切换官网、latest入口，nginx检查和公网复核通过；feed仍保持旧值 |
| FEED_COMMITTED | 最后原子更新持久current并核对公网签名字节；不可逆推广边界 |
| COMPLETE | 核对各组件、恢复timer、释放租约并输出结果 |

GitHub公开前可通过认证读取draft材料；tag和资产名决定的最终下载URL可以预先写入目录，但在公开且可下载前不得推广该目录。服务先准备好，再公开新客户端；不宣称跨GitHub和服务器存在原子事务。

服务器 `phase` 持久化RESERVED、CATALOG_READY及之后的粗粒度阶段；BUILT/DRAFT_READY属于CI结果，STAGED/BACKED_UP记入同一账本events。后台systemd worker持有共享锁完成一次变更，SSH只提交请求并轮询有界JSON；客户端断线不会直接杀掉升级进程。worker中断后显式reconcile再重试同一操作，依摘要和持久维护标记继续。

Go/Web已就绪但Release公开失败时，保留真实的部分完成状态，允许从公开阶段恢复；不为取得“全绿”盲目重装或回滚数据库。Release已公开但镜像失败时，不推广current，修复下载再继续。稳定版发布不要求各设备同时安装。

## 8. Go升级、备份与迁移

- 每次统一发行安装同批Go程序，版本号相同不等于二进制内容相同；用commit和摘要核对。不现场编译，不自动修改依赖或安装身份。
- 默认仅自动进行同schema升级：迁移前缀一致、已有schema受支持、配置兼容、备份通过。目标schema变化时，在停服和公开前进入 `MIGRATION_APPROVAL_REQUIRED`；经独立评审、升级/恢复演练及本次明确授权后再恢复流程。
- 不把维护窗口中的写入误当成可丢弃数据。已有笔记及附件仍须保全，与首个正式版本前是否承诺客户端向后兼容无关。
- 升级前暂停配对备份timer并等待已有job结束；不直接叠加调用会自动恢复旧服务的原service。停服后使用旧程序的既有成套备份实现，覆盖SQLite、附件以及独立epoch和运行配置的恢复材料。
- 备份必须额外保留不可变的本次release-id恢复点。现有daily/weekly文件可能被同日下一次备份替换，不能单独充当每次发行的唯一恢复点。敏感材料加密且权限受限，备份恢复私钥留在服务器外；不上传明文数据库到CI。
- 发行恢复点包含保留的原始程序和 `attempt-NNNNNN` 加密备份代次；中断的代次原样保留，重试创建新代次，完成标记及摘要落盘后才设置backup_complete。原始程序只保存一次，不以新程序覆盖。
- 新程序先验证身份，再切换固定程序/Web入口。保留epoch、允许列表和现有开关，尤其不能因为附件目录存在而把scope改成all。健康检查含本机/公网health、实际程序版本/摘要、只读schema/迁移、协议能力、Web首页和引用资源；单一healthz 200不能替代全部检查。
- Web包的release.json仅在磁盘核对；Go现有资源白名单不公开此文件，不能用公网请求该文件作为健康检查。公网核对/app/和全部构建资源。官网保留固定updates链接；latest DEB通过既有latest-deb.conf的302更新，nginx校验/reload后等待新worker入口核验通过。
- 不要求零停机；备份大小和迁移决定维护窗口，需实测。确认备份和升级成功之前不清理旧程序或恢复点。

## 9. 并发、序号与幂等

检查/构建演练可以并行；首版正式发行入口只允许一笔未完成发行。发现另一笔尚未完成时明确返回BUSY及其release-id，维护者可查询或恢复该笔，不隐式取消它后部署新版本。生产协调使用全局GitHub组 `cancel-in-progress: false` 加服务器租约，不能沿用按tag分组保护生产，也不能把GitHub默认pending替换当成可靠业务队列。

首版不依赖 `queue: max`。该字段已经本轮真实GitHub接受并运行，但现有actionlint1.7.12不认识它；若以后扩展为多发行排队，须先解决校验器兼容及完整排队/排序验收，不能宽泛屏蔽诊断。绕过入口直接推送冲突tag时仍须明确报告未部署/冲突，而不是把被取消的任务视为发行完成。

服务器每次状态转换持有flock，并以root账本维护跨SSH请求的持久租约。租约绑定release-id、commit、清单摘要、源run、阶段和预留序号；其他发行不得绕过它。定时备份在维护标记或共享锁被持有时由root ExecCondition跳过，构建期间不长期阻塞备份。工作流中断后先reconcile，不自动抢占或盲目回滚；没有按时自动过期并抢占生产租约的机制。

序号在该锁和租约下分配，严格大于线上及账本已预留序号；不能仅并发读取线上current后各自加一。现有build-catalog-manifest支持DJHX_CATALOG_SEQUENCE覆盖，可用作传入已预留值的接口；不能由调用者随意指定未预留序号。相同发行重试复用冻结目录字节；签名过的序号不用于另一份payload。过期目录、撤回和推广后的修复使用更高序号，历史catalog保留。目录issued_at/expires_at仍遵守[更新契约](automatic-updates.md)，序号不因换源、重启或恢复而重置。

上传可按固定目标重试；特权切换失去确认时先查询账本和实际文件摘要。相同字节已经生效则返回已完成，摘要冲突则停止；不能把连接超时当作“服务器一定未执行”。

冻结包先作为不可覆盖的draft附件持久保存并回读核验，再上传服务器。重试若尚无冻结包，只能在RESERVED且未钉住bundle摘要时用reserve的renew_unfrozen申请更高序号；旧序号烧掉。冻结后不得用该参数重新签名。

## 10. 权限与文件处理边界

staging不可公开，只允许koril写入指定命名空间；root控制器不得信任其中脚本、所有者信息、符号/硬链接或路径。归档拒绝绝对路径、上跳、特殊设备、链接和异常大小；文件打开/提取/替换需防符号链接和TOCTOU，不以校验后再次按可替换路径读取作为安全边界。

root只写固定白名单目录，控制器及依赖不置于koril/应用可改写位置；从应用可写路径读取旧链接时，不以其目标决定root递归删除或写入。生产参数、租约和信任配置不能由上传清单覆盖。

日志只输出版本、commit、摘要、阶段、退出类别和健康结果。密码、SSH私钥、token、邀请码、笔记正文、原始数据库/epoch、完整运行参数不输出、不附GitHub artifact。清理只作用于本次已经核定的临时目录；不能自动删除旧安装包、历史catalog或未确认恢复点。

公开制品始终校验实际字节的完整大小与 SHA-256。大于 4 MiB 的制品按 4 MiB Range 下载。同一次校验内遇到传输截断或临时网络故障时，从已累计的偏移继续。只有发出 Range 的请求可接受 206，Content-Range 必须精确匹配请求起止和清单总大小。服务器以 200 忽略 Range 时重置累计摘要再全量读取，最多从非零偏移重启 2 次。单文件请求预算为向上取整的块数加 3。拒绝超长、错误范围、编码变换或最终摘要不符。偏移与摘要只存在本次进程中，worker 退出后再次恢复会从本阶段首个文件开始。

## 11. 失败与恢复

| 失败位置 | 行为 |
|---|---|
| 检查、签名、空间或预检失败 | 不触及生产入口；保留诊断，明确阻止推广 |
| 备份失败 | 不安装新程序；按先前运行状态恢复服务和timer |
| 同schema新程序失败 | 先停止失败程序，回切已保存且兼容的旧二进制/Web，保留当前数据库/epoch；验证健康后报告回退 |
| 已有schema变化 | 不自动恢复旧DB或强行启动旧程序；保留现场/恢复点，等待明确恢复或向前修复 |
| 官网/latest切换失败、feed未推广 | 恢复官网/latest原入口；程序状态单独记录，不假装全流程回滚 |
| feed推广开始后失败 | 读取实际current和账本，保守按可能已被客户端接受处理；只向前修复，不回退序号 |
| 通知、结果记录或本机连接失败 | 不再次部署；查询远端账本，补齐记录并返回可核实的状态 |

失败不能将任务显示为完整成功。收尾仅恢复本次暂停前已启用的timer和先前运行状态，不重启原本被维护者停用的服务/功能。root控制器启动前即建立必要恢复标记和退出处理。

## 12. 实施和验收门槛

验证结果见[实施记录](../docs/release-automation-validation.md)，前期环境能力见[可行性记录](../docs/release-automation-feasibility.md)。实现与正式发行的验收门槛如下，逐项以实际记录为准：

1. 发布CLI的脏工作区、版本/code、Gitea/GitHub main/tag身份、既有资产摘要冲突和resume测试。
2. 主工作流/可复用工作流串联、最小权限、生产tag门禁、draft读取及自动公开测试；不借事件递归假设连接任务。
3. 正式controller的上传截断/篡改/路径攻击/目录竞争测试，以及多个发行和备份任务并发、断线后reconcile、签名过期和序号预留测试。
4. 同schema升级成功、备份失败、健康失败、Web首次目录转换、nginx失败、schema审批及禁止自动恢复DB的隔离验收。
5. 在独立测试feed/站点验证“包可下载→页面→current最后推广”，注入推广后失败并确认只向前修复。
6. 维护者观察的首次真实发行：核对全部公开资产、Go/Web部署、官网镜像和签名current，并单独记录实际客户端覆盖升级。此前沙箱、构建或spec完成均不能替代此项。

本规范按[ADR-0028](../docs/adr/0028-automated-release-deployment.md)替代 [ADR-0019](../docs/adr/0019-update-catalog-website-ci.md) 中部署必须在本机输入sudo密码、CI不持受限服务器写能力的旧边界；原历史记录不改写。
