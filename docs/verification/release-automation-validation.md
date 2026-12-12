# 生产自动化实施与验证

日期：2026-12-05。实施分支：`codex/production-release-automation`。行为以[完整契约](../../spec/automated-release-deployment.md)为准，日常命令见[生产发行操作](../production-release.md)。本记录不表示已公开或部署目标发行；首次正式publish及真实客户端覆盖升级留给维护者单独验收。

## 交付与安装

- 实施统一发行CLI、不可覆盖draft附件、冻结部署包、受限SSH传输、root账本/租约、同schema Go/Web升级、配对加密恢复点、镜像/官网/latest及最后current推广；添加独立部署检查workflow。旧catalog workflow改为只读。
- root生产设施安装源码为 `132134b7036321e69f75ce28a9266a80f3f9865e`；上传源码与Linux验证器先逐项核对SHA-256，再复制到root私有快照安装。安装12个受控文件，摘要保存在服务器 `/etc/djhx-memo-deploy/installed-hashes.json`；已验证root归属、权限及摘要，visudo通过。
- GitHub `production` Environment只允许tag `v*`，没有branch策略；安装专用受限SSH钥和固定主机公钥两个Environment Secrets。密码、sudo密码与备份解密私钥未进入GitHub。正式tag仍须来自已审阅main，由CLI和生产job核对。
- 维护者工作站受限钥保存在Git忽略目录；原人工SSH钥保留。服务器authorized_keys只追加forced-command公钥；精确免密sudo只允许无参数固定控制器。备份服务增加root ExecCondition，未重启线上Go服务。

## 本地、Linux与GitHub

- 新增33项回归：Linux全部通过；Windows通过16项，17项POSIX控制器测试明确跳过。涵盖身份、迁移前缀、版本前置检查、无副作用dry-run、resume定位新run/attempt、附件同摘要复用与不同摘要拒绝、路径/链接归档攻击、序号预留、租约、阶段CAS、worker失败、失联reconcile、feed只向前及公开前重新核验。
- GitHub部署检查：[首次失败](https://github.com/Koril33/djhx-memo/actions/runs/47454673661)、[修正后通过](https://github.com/Koril33/djhx-memo/actions/runs/47455318131)、[恢复检查补充后通过](https://github.com/Koril33/djhx-memo/actions/runs/47457271298)、[最终33项及工具检查通过](https://github.com/Koril33/djhx-memo/actions/runs/47458967910)。最后一轮源码为 `a7d71891d5c10001bd8cd6eae3438a1782b69546`；检查为Windows/Linux脚本、版本/文档检查及Linux验证器/Go候选构建，均没有生产Secrets。
- 完整手动构建：[release run](https://github.com/Koril33/djhx-memo/actions/runs/47456789756)，源码 `7d1944e09482f838e609e393de10c4cf0c4797f9`。版本检查、core/server检查、Windows签名安装包、Android原证书APK、Linux DEB、Go包和Web包全部通过。release和production按手动构建契约跳过；没有因此公开Release或部署应用。之后修改只涉及部署恢复/校验设施，原生应用源码未变。
- 实际GitHub附件API演练使用维护者预建的非v临时tag：私有draft上传/认证下载成功，同摘要复用成功，不同摘要被新helper拒绝；始终是draft，结束后删除该draft与临时tag。前期GITHUB_TOKEN及workflow_call能力验证另见[可行性记录](../research/release-automation-feasibility.md)。
- Actionlint 1.7.12、版本副本检查、文档链接/OpenAPI引用、Python编译和Git差异检查通过。版本治理、下载材料、旧部署预检回归也分别运行，不因旧入口退居应急参考而删除既有测试。
- 既有版本治理22项、下载材料3项、旧部署预检10项回归通过。Gitleaks 8.30.1检查916份可公开源码、全部本地可达refs及提交元信息，三类结果均为0条发现；不据此宣称没有漏洞。

## 真实服务器隔离演练

运行[显式root沙箱工具](../../scripts/tests/run-deployment-sandbox.py)。每个场景使用新建数据库、epoch、附件区、备份区、版本目录、独立systemd单元和仅监听127.0.0.1的独立Nginx；应用单元额外屏蔽生产数据路径。旧程序为已安装Go程序的复制件，新Go候选为已核验GitHub构建制品。控制器是本轮实现，未替换生产入口。

五项通过：

| 场景 | 核实结果 |
|---|---|
| 正常发行 | prepare重复执行；真实旧程序配对备份和CMS加密；首次Web实体目录转换；新Go/Web运行；镜像、官网、真实Nginx latest302校验；current最后从25到26；重复提交同字节可恢复 |
| 备份失败 | 不安装新程序，旧服务恢复，timer恢复 |
| 新程序健康失败 | 同schema旧程序/Web回切成功；没有自动恢复数据库 |
| 停服后真实SIGKILL | 维护标记持久保留；重新读取账本后从已停服窗口继续，最终Go/Web及下载/feed完成 |
| 备份后安装前I/O失败 | 旧服务恢复后不再复用旧backup_complete；下一次建立第二个恢复代次，第一代加密文件摘要保持不变 |

隔离演练的原生文件与catalog是测试材料；仅沙箱测试对象显式替换catalog校验方法，不产生受生产信任根认可的新目录。生产控制器没有bypass。独立使用已安装的生产固定验证器验证现网签名目录成功，篡改签名后拒绝；正式新catalog的签名与全链路公开由首次真实发行验证。全部临时服务、Nginx、目录均已清理。

## 已安装入口验证与线上保全

- 受限生产钥实测status返回IDLE；限定上传成功，截断、超长、摘要错误、目录穿越、未知操作、额外JSON字段均失败；任意shell、SFTP命令和端口转发被拒绝。测试上传仅用独立临时命名空间并已清理，没有为目标发行申请生产租约或预留序号。
- 与现有备份相同的User、ProtectSystem=strict、ProtectHome配置中，ExecCondition空闲允许后续命令，共享锁忙时跳过后续命令。临时测试单元与标记已删除；未通过运行真实备份service来停服。
- 安装后比较生产PID、程序摘要、实际argv指纹、epoch摘要、服务端schema、备份timer启用/运行状态，以及公网current、官网、Web首页字节摘要：全部与安装前一致。服务端仍为原程序，schema8、签名current序号25。未改账号范围、未公开正式Release、未创建目标稳定tag。

## 非预期情况与处理

1. 新workflow未在GitHub默认分支时，workflow_dispatch返回404。改用专用测试分支push入口；首次只改workflow但path过滤未包含自身，未触发，补齐过滤后实跑。没有提前改main。
2. 首轮Linux工具job沿用runner Python 3.10，缺tomllib；显式安装Python 3.11后通过。Windows文档检查默认cp1252不能解码中文，设置PYTHONUTF8后通过。
3. 独立交叉评审发现并修正：不可公开的Web元数据被当健康URL、真实latest302未更新、新官网缺feed链接、prepare派生目录妨碍重试、停服窗口中断无法继续、resume跟错run及无账本无法恢复。
4. 后续交叉评审修正临时链接中断、bootstrap旧Web半复制、reserve账本/租约半提交、恢复点覆盖、旧attempt状态竞争、旧服务恢复写入后的备份陈旧、历史SERVICE_READY先公开后检查的问题；相应回归和真实故障演练通过。最终复审未发现新的阻塞；这不等于绝对没有其他缺陷。
5. Nginx reload完成命令返回时新worker未必接管；隔离最新下载入口短暂落到旧302。部署器增加有界轮询后再推进。另一轮沙箱fixture把旧current建成0600，Nginx读取403；修正为符合现网的0644后通过，此问题未发生在生产。
6. 现有备份service启用ProtectSystem=strict，guard不能按普通部署器的读写方式打开锁；改为Linux支持的只读FD独占flock，并在相同加固配置中验证。直接读取瞬时oneshot状态会因systemd回收清空执行元数据，验证改为观察后续受控命令是否实际执行。

7. 收尾补齐构建期并发门禁：不能等服务器reserve之后才发现另一发行；CLI检查其他未完成正式tag run，服务器另行拒绝低于现网的版本。首次预检查询全部run，避免GitHub main尚无新workflow时按文件名查询再次404。

## 首次正式发行仍需记录

维护者审阅合并后运行dry-run和publish。正式tag触发的draft→生产Go/Web→公开Release→镜像/latest/官网→签名current整条链，以及真实设备覆盖升级尚未在本轮以目标稳定版本运行；不以本记录或沙箱代替这次验收。执行后补充真实Release、run、维护窗口、Go/Web身份、current序号和各设备结果。

## 首次正式tag运行的阻塞：Python初始化顺序

2026-12-05，维护者从已合并main提交 `5a78d87785d1653edc2f737ccdd38544ebb8fa56` 发布 `v0.2.15`。[实际run 47470369464](https://github.com/Koril33/djhx-memo/actions/runs/47470369464) 的七个检查/构建job及draft汇总成功；`production / deploy`在 `Enforce reviewed immutable tag` 失败：版本脚本导入tomllib时报 `ModuleNotFoundError: No module named 'tomllib'`。

原因是production-release工作流先运行版本检查，后安装Python 3.11；tomllib从Python 3.11起提供，runner当时的默认解释器不能导入。此前手动构建跳过生产job，其他检查job已先安装Python，因此没有覆盖这处步骤顺序错误。此问题属于实际生产编排遗漏，不属于本机代理或GitHub下载故障。

修复将setup-python提前到所有Python命令之前，不弱化源码/tag门禁、不增加依赖。诊断时确认Release仍是draft，生产控制器为IDLE，SSH凭据安装和部署步骤均未运行。保持既有tag与附件不动；旧tag绑定的工作流不会因main后续修正自动改变，恢复旧发行需另行选择符合固定源码/不可覆盖规则的方式。

本机对同一run做只读GitHub API探测：清除HTTP_PROXY/HTTPS_PROXY/ALL_PROXY变量后成功（约0.86秒），显式使用HTTP代理127.0.0.1:7897也成功（约0.73秒）。这是当次环境观察，不代表其他终端或网络时段必然可直达GitHub；代理配置方式已加入[操作文档](../production-release.md)。

修复支本机运行33项回归（通过16项，17项POSIX跳过）、版本副本、文档链接、Actionlint 1.7.12与Git差异检查通过。没有重跑正式发行或移动tag；这些检查不代表旧tag的生产job已恢复。

## 固定旧发行的恢复入口补齐

Python顺序修复已合并至Gitea main `5696f11`，但仅合并这一补丁无法改变旧tag工作流。原resume在无服务器账本时总是重跑旧构建，也因此无法处理本次“已有草稿、尚未取得租约”的失败。恢复修复分支为 `codex/resume-fixed-release`。

新入口先识别原deployment-manifest；存在时同步已审阅main的部署编排，产品源码和安装包仍固定到 `v0.2.15 / 5a78d87785d1653edc2f737ccdd38544ebb8fa56`、原run `47470369464`。两份checkout避免混入新main产品内容；无manifest时保留失败构建的原有处理。命令见[首次发行恢复操作](../production-release.md)。

真实GitHub只读恢复演练：[47475742718](https://github.com/Koril33/djhx-memo/actions/runs/47475742718)，source-check成功验证旧产品tag/提交、原push run和Python 3.11下的原产品版本，deploy按verify_only明确跳过；没有取得production Environment或SSH钥。脚本检查：[47475746486](https://github.com/Koril33/djhx-memo/actions/runs/47475746486)，Windows/Linux与Linux工具构建全部通过。身份检查的自动化提交为 `13eca07`，产品仍是上述原提交。

最初两次只读演练（47475247786、47475456782）尝试用contents:read下载草稿manifest失败。没有通过增加演练写权限绕过；改为预检只读Git/原run元数据，现有写权限的deploy job在SSH访问前认证manifest。使用本机owner权限执行check-manifest、指向旧tag独立worktree，实际验证原草稿身份及source_run成功。该验证不申请生产租约、不签名、不部署。

production Environment已配置为仅`v*`tag及精确main分支，保留原Secrets；普通分支不能取得生产钥。独立鉴权评审确认分支门禁、只读模式、两份源码、manifest前置验证与nonce/SHA竞态处理没有发现新的阻塞。root控制器、SSH授权及生产数据未改动，正式恢复仍由维护者审阅合并后运行resume。

最终回归：[47476104067](https://github.com/Koril33/djhx-memo/actions/runs/47476104067)，Linux全部47项通过，Windows30项通过、17项POSIX跳过，Linux工具构建通过。负向门禁：[47476109259](https://github.com/Koril33/djhx-memo/actions/runs/47476109259)，在普通测试分支明确请求verify_only=false，source-check按预期报REVIEWED_AUTOMATION_REF_REQUIRED，deploy跳过且未进入production Environment。本轮另通过Actionlint、版本副本、文档链接、差异检查及源码/历史/提交元信息密钥扫描（均0条发现）。测试没有移动v0.2.15、重建安装包或启动生产恢复。

## 首次Go/Web切换回退：Nginx临时目录属主不符

2026-12-05，[恢复run 47507093370](https://github.com/Koril33/djhx-memo/actions/runs/47507093370)通过source-check及制品准备，预留序号26、完成备份并尝试upgrade-service。真实Web资源健康检查报PUBLIC_ASSET_MISMATCH；账本在北京时间18:04:35记录SWITCH_STARTED，18:05:48记录ROLLED_BACK_SAME_SCHEMA，phase保留CATALOG_READY，未推广current。

检查发现Nginx实际worker为www-data/UID33，而`/var/lib/nginx/proxy`为UID65534、模式0700；Nginx错误日志在对应时间连续报告大JS请求的临时文件open失败（Permission denied），下载被截断。该属主如何形成未确认。本机GitHub代理不涉及此故障；先前小型沙箱JS未触发这一落盘缓冲路径，不能代表真实大资源传输通过。

修复仅将这个已核定目录的属主调整为实际worker UID33，保留0700及原组；以NOFOLLOW目录FD遍历核验，实际改变1项，没有修改应用二进制、workflow或签名材料。修复后现网6个Web资源全量下载的大小及SHA-256均与磁盘相同。另起仅监听本机的隔离代理，使用同一修复后的临时目录、限速强制落盘，验证0.2.15候选的6个真实资源：最大JS为797916字节，全部摘要一致，日志确认触发临时文件缓冲。临时代理/上游/目录均已清理；测试未重启生产服务。

回退后核实旧Go 0.1.11正常运行、二进制摘要与保留原件一致，实际argv指纹和epoch与升级前一致，服务端迁移前缀/schema8一致，Web指向保留的旧目录，备份timer运行，current仍25。没有自动恢复数据库。确认原恢复点完整、真实资源验证通过后，在部署锁内保存原账本快照并记录OPERATOR_ACK_NGINX_TEMP_OWNER_REPAIRED_AND_REAL_ASSETS_VERIFIED，解除本次rolled_back标记，保留CATALOG_READY/固定包/序号26，并令backup_complete=false，要求下一次恢复新建备份代次。

此处只修复服务器运行环境并记录人工确认，没有重新发布。维护者可以直接使用同一release-id执行resume；无需先合并此文档记录或更改tag/版本。

## 本机状态查询中断与公开附件截断

2026-12-05，维护者恢复产生[run 47526910190](https://github.com/Koril33/djhx-memo/actions/runs/47526910190)，本机等待器报COMMAND_FAILED: gh退出；远端当时仍在运行，Go/Web已SERVICE_READY，Release已公开。该错误来自打印run URL之后的gh run view查询；原助手未保留stderr，具体非零退出原因未确认，不能据此认定远端任务失败。新增只读轮询超时/有限重试，不重试任何派发或发布写操作。

此后远端confirm-public-release确实失败PUBLIC_ASSET_MISMATCH。逐项核对GitHub API资产digest与原manifest全部一致，但独立下载APK复现：HTTP200、Content-Length40966010，实际EOF34321575字节。不能用API摘要或修改清单绕过实际下载校验。

新增4MiB Range传输模块，严格检查206范围和最终大小/SHA，支持截断续传及忽略Range的重置全量，限制请求预算；独立安全复核未发现降校验或新增特权执行入口。实际经维护者此前授权的7897代理，通过仅监听服务器loopback的临时SSH隧道下载6个公开原制品，全量大小/SHA均正确，APK约112秒。随后先放root拥有的http.py，再更新controller导入与安装摘要；应用和workflow未修改。所有57项Linux回归通过，Windows40项通过、17项POSIX跳过，含7项HTTP边界及3项状态查询故障测试。

临时代理只配置在该release-id的systemd worker drop-in，memo.djhx.site/loopback走NO_PROXY，不改变Go运行环境或其他服务。首次切代理只终止只读确认worker，不重启应用、不重签；随后用已审阅main的同一流程建立[继续恢复run 47530434771](https://github.com/Koril33/djhx-memo/actions/runs/47530434771)，继续固定原tag/制品。临时隧道与drop-in在确认完成后清理；本轮不把临时本机代理当作未来无人值守出站网络已解决。

最终run成功、账本COMPLETE；Go/Web和官网为0.2.15，签名current序号26，租约释放、timer运行、epoch和schema保持，临时出站设施清理。实际核验及设备验收边界见[0.2.15正式记录](../releases/0.2.15-validation.md)。
