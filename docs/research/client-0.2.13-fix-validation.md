# 0.2.13 基线三项修复：实施、验证与服务端更新

日期：2026-12-03。实现提交 `e2b6884295320d3bcae412728af509eac3f78708`，分支 `codex/0213-client-fixes`，基线为 `v0.2.13` 加调研提交 `080b808`。本轮范围是首次同步、删除已吊销设备记录、桌面切换笔记；Windows 输入法错位继续暂缓。

维护者在调研后明确授权实施、测试、提交并推送 Gitea，随后授权直接更新/重启 `memo.djhx.site`。本轮没有创建 PR、合并、打 tag、公开客户端 Release 或推广更新目录。客户端仍待维护者审核分支后决定发布；生产服务端和 Web 已按单独授权更新。当前文件补充原[调研交接](client-0.2.13-fix-handoff.md)，原始测量和原型记录保留其当时边界。

## 1. 最终实现

正式行为以 [修复契约](../history/release-scopes/client-fixes-0.2.13.md)、[原生 API](../../spec/openapi.yaml)、[Web API](../../spec/web-openapi.yaml)、[bridge](../../spec/core-bridge.md) 为准。无新增依赖、协议变更或本机 schema 变更；服务端追加 schema8，不修改已有迁移。现有客户端版本元数据不作为新的公开发行版本，本轮服务端候选构建注入 `0.1.11-dev` 与上面的完整实现提交。

### 首次同步

根因是目标账号未启用已经实现的快照引导。原生端为获得最终一致列表，串行回放历史并在最后统一发布；Web 直接读取服务端当前状态。调研时 Koril 有 50 条当前记录、7,898 条历史，历史 JSON 约 14.5MB；大量已删除/永久删除记录的旧历史不能提前暴露。HTTP 往返次数使原生回放耗时显著。

没有改写同步算法，也没有清库、裁掉历史、增大 Pull limit、跳到 head 或放松一致性。生产只向原有快照账号名单追加 Koril，保留另两个账号、epoch、快照目录和全部其他参数。已完成空间继续增量；新设备/新资格空间使用能力协商。已有绑定 legacy_pull 的未完成会话，按既有重认证/恢复规则处理，不能把普通退出再登录一概称为全新首次同步。

既有合成对照复核数据见[首次同步调查](first-sync-0.2.13.md)及[结果 JSON](first-sync-0.2.13-results.json)：同为 50 记录/7,898 次写入，每个请求注入 200ms，Windows 10 完整窗口列表 36.730s→1.603s，Android 实际 JNI 38.462s→1.215s；160 次请求降至 5 次。Android 不注入等待的 JNI 样本为 0.253s。正式游标、最终正文/版本、outbox 与暂存区均核对。

这些是隔离服务/合成数据的单次样本，不是更新后 Koril 的真实密码登录、生产 RTT、Android Compose 首帧或 p95。本轮没有取得或提取 Koril 密码/token，生产实际新设备端到端计时仍由维护者验收；不能据此承诺所有账号、所有设备均为固定 1 秒。

### 删除已吊销设备记录

新增 `devices.hidden_at`、`DELETE /v1/devices/{id}/record`、core `forget_device` 及 Windows/Linux/Android/Web 按钮与确认文案。原 DELETE 仍是吊销。删除仅隐藏本账号已吊销设备，保留身份归属和吊销凭据，不删除该设备的笔记或账号。重登与清除 hidden_at 在同一登录事务中完成。

删除事务重新校验操作者的确切会话及目标状态；活跃目标409，已吊销204，重复204，非法/不存在/跨账号404，失效操作者401。列表的可选 `can_remove` 用于旧服务兼容，不代替授权。旧服务缺字段时新端不显示删除按钮。

四端使用设备区域状态；捕获空间/会话代次，避免旧请求删除新账号的行或复活旧行。成功移除后再刷新，刷新失败与删除失败分别呈现；未知网络结果保留可重试记录，409刷新并提示已经重新登录。Web 保留 Cookie、CSRF、Origin 及原生 token 边界。

### 桌面笔记切换

`NoteNavigation` 串行协调 flush/get，安装前校验最新目标、空间及逻辑文档代次；`EditorSession.open` 在异步 flush 后再次检查归属。普通 note→note 切换不再使用全局 busy，只保护编辑输入，保存失败保留旧笔记和未确认正文。

EditorView 按空间复用，笔记采用各自 EditorState，保留逻辑 documentKey 对附件、预览、搜索等迟到回执的保护。只缓存两个非当前状态，超过既有 128KiB 大笔记门槛不缓存；正文或 generation 不一致时新建状态。普通列表点击不抢回源码焦点，全局搜索命中仍选择并聚焦实际匹配内容。

最终原生测试发现直接恢复 scrollTop 会受 CodeMirror 虚拟行高估算影响：原700回到1171。正式实现改用 `EditorView.scrollSnapshot()` 的文档锚点，重测700→700。该修正是本轮实现测试后的收口，不能把先前像素原型直接当作最终实现。

## 2. 实际执行的验证

所有业务测试使用临时库、合成正文和独立账号。VM 原生应用使用独立标识 `app.djhx.memo.clientfixes`；Android 使用 `-PisolatedValidation` 包，未覆盖用户正式客户端。以下“通过”不包含被忽略的测试。

| 层次 | 实际结果 |
|---|---|
| Go | gofmt、Ubuntu `go vet`、完整 `go test -race -count=1 ./...` 通过；原有迁移测试期望7→8、未来版本8→9随正式契约更新，旧断言未弱化。golangci-lint未运行。 |
| 新设备契约 | [共用声明场景](../../spec/conformance/device-removal.json)由 server HTTP 和 core 联调分别执行；另覆盖旧操作者替换、事务回滚、10轮删除/重登竞态、实际schema7升级，以及Web成功204/重复204和Cookie/CSRF/Origin拒绝。 |
| core | fmt、严格 clippy all-targets、88项单元测试通过，1项忽略；真实Go联调15/15通过（不是以忽略状态计算通过），包含首次引导、故障恢复、分享、附件及原生/Web共存。 |
| 桌面自动检查 | Svelte check 0错误/0警告，ESLint通过，76项测试通过，Vite及Windows/Linux原生编译通过。7项新增测试覆盖最新导航、取消/新意图、保存失败、flush后guard、历史隔离、generation失效、缓存/大笔记边界。 |
| Windows 10 / WebView2 | 实际普通切换保留同一个 `.cm-editor`，MutationObserver未观察到全局按钮disabled变化；A滚动700→B→A仍为700，A编辑/撤销不污染B；全局搜索在复用视图上打开正确笔记、选中 `RAPID_B` 并聚焦源码。真实Go设备页点击删除后行与API均消失，重复操作成功。 |
| Ubuntu 24.04 / WebKitGTK | 原生应用运行，实际输入合成A/B并往返切换，正文正确，同一个AT-SPI编辑器对象保持；真实登录隔离HTTP服务，在实际设备页点击删除，API/UI均隐藏，重复204。没有把Linux编译当GUI验收。 |
| Android | 从本轮core重新编译arm64-v8a/x86_64 JNI及bindings；JVM、lintDebug、debug APK和test APK构建通过。API35/x86_64：真实JNI吊销→删除→重复→旧凭据失败→同ID重登可见、本地待发笔记保全1/1；Compose确认/旧服务无按钮及未知网络结果保留2/2；原有账号、编辑器中文组合/旋转与空间刷新隔离回归7/7。arm64仅编译，未执行真机。 |
| Web | check 0错误/0警告、4项单测及构建通过；最终提交的Go服务和Web资产上，新设备删除浏览器用例在Chromium/Firefox/WebKit/mobile-WebKit四配置通过。使用自签名回环TLS测试代理，未把它当生产Nginx安全配置测试；未运行全部Web端到端矩阵。 |
| 文档/安全 | Markdown/OpenAPI引用检查、Git diff检查通过；Gitleaks对可达历史、源码快照、提交元信息均0命中。它不等于没有漏洞。最终文档提交后再复查并记录推送。 |

本机使用了等价分步命令，不能宣称全部 `validate-local.sh` 模块入口均绿色。公开复现入口仍是仓库脚本；Go真实联调可使用 `DJHX_SERVER_BIN=<自有临时Go服务二进制> cargo test --locked --manifest-path core/Cargo.toml --test server_integration -- --ignored --test-threads=1`。Android新测试类在 `android/app/src/androidTest`，真实JNI用例需显式提供回环serverUrl和自有fixtureUser/fixturePassword，缺少夹具会跳过。不得把跳过算通过。

### 已知失败与验证边界

- Android全量detekt不是绿色：当前18项，与调研基线 `080b808` 的同一套分析规则得到的18项逐项文件/规则/消息一致；本轮新增代码告警已消除，未修改规则、baseline或屏蔽目录。包括既有LargeClass、复杂条件、文件命名和格式问题。
- Android模拟器一度发生FocusEvent超时/ANR，连既有编辑器测试也无法运行；保留失败记录，冷启动同一AVD后，最终独立JNI1项、设备UI2项及已有回归7项全部通过。初次测试还暴露夹具未等待异步快照，以及错误提示插入后目标行离开可见区；测试改为等待实际bootstrap完成，并同时核对保留的数据行及可见错误提示。
- Windows一次尝试在运行时替换Tauri invoke制造故障；该属性不可写，未形成有效故障注入，因此不计为原生故障测试。迟到get/save与保存失败的证据来自新增单测；真实GUI只记录实际执行的场景。
- Windows原生光标离屏/输入法问题未调查和修改；桌面中文组合、隐藏/退出与导航的全部交叉时序没有完成VM矩阵。Android中文组合通过不能替代Windows此项验收。
- 未做20次冷/热p95、并发大账号、完整像素录像、桌面图片/预览所有故障时序、双语/主题/读屏全组合或Android arm64真机验收。本轮是修复分支验证，不是完整v1设备矩阵/客户端公开发布批准。

### DR/NS交接清单映射

| 清单 | 当前覆盖与剩余 |
|---|---|
| DR-01～04 | HTTP/bridge共用契约、schema7→8、所有权/会话重验、活跃409、幂等及登录竞态均有有效测试；过期操作者沿既有鉴权回归，过期但未吊销目标没有单独新增GUI样本。 |
| DR-05～07 | 局部操作/代次保护经独立静态复核；原有刷新隔离、Android未知网络结果、core/JNI待发笔记保全通过。未逐端完成“服务器已提交但连接丢失”的真实网络故障矩阵。 |
| DR-08 | 四端实际设备页已执行；双语、主题、小屏、读屏完整组合未全部验收。 |
| DR-09 | 迁移、race、真实core联调、生产配对备份与同机副本升级、schema8兼容回退重登往返通过；没有在生产人为触发失败回退。 |
| NS-01～03 | Windows实际DOM/disabled及滚动/撤销，Linux实际切换；缓存/保存失败有效单测。全套跨空间同ID、redo、大笔记内存峰值和真实磁盘故障GUI尚未逐一执行。 |
| NS-04～06 | 组合/生命周期守卫保留并静态复核，最新目标/迟到回执单测通过；实际全局搜索命中与焦点通过。Windows所有IME/生命周期竞态、目录每种模式未完成原生矩阵。 |
| NS-07～09 | 既有单测和真实core跨空间/同步/附件场景通过，逻辑documentKey未删除；桌面所有模式、主题、附件/预览及冲突迟到GUI组合未逐项重跑。 |
| NS-10 | 已执行check/lint/76单测及两套原生GUI；测试层次如上，不以代码静态复核替代原生结果。 |

## 3. 生产更新与回退

生产候选已按维护者授权上线，源码为 `e2b6884`，服务端schema7→8；Web同步增加删除记录UI。独立静态复核见[评审记录](../reviews/client-0.2.13-fixes-review.md)。

1. 在服务运行时以SQLite backup制作同机root私有副本，候选程序完成7→8迁移，再以schema8兼容回退构建打开。按旧列计算全部既有表行摘要，均保持；epoch摘要、quick_check均通过。未将真实库下载到工作区。
2. 保留原二进制、全部启动参数、systemd配置、旧Web资产和epoch。停止配对备份timer并确认job空闲，停写后运行既有配对备份流程，验证对象归档并加密保存，显式保持自动GC关闭。备份位于服务端root私有 `/var/backups/djhx-clientfixes-*`，不入仓库。
3. 正式库离线追加迁移8，在接纳客户端前比较全部既有业务表行摘要，完全一致；恢复服务账号对数据库/WAL/SHM/epoch/lock的所有权。
4. 原子替换候选二进制和Web资产，systemd追加独立drop-in `zz-client-fixes-0213.conf`。只把Koril追加到原快照名单，2→3，未启用all；其余argv逐项核对相同。
5. 本机/公网healthz、线上Web首页资产、实际进程二进制hash、schema8/quick_check通过；epoch、Nginx配置、官网symlink及更新current摘要不变，配对备份timer恢复active。本次从停timer前至完成验证约4.27秒，不是实际逐请求可用性监控的停机SLA。
6. 首次执行在停服前因生产Python的tarfile不支持新filter参数而中止，当时服务/配置均未更改；改为先严格校验所有成员路径且禁止链接的兼容提取后重新执行成功。没有把该预检失败掩盖为一次成功更新。

公开制品摘要（未含备份、账号UUID、凭据或正文）：

| 制品 | SHA-256 |
|---|---|
| 当前服务端 | `42b49a6842f2328887614de5b730c8847d0983c0bf90e35997b2a8ac654ba0a1` |
| schema8兼容回退 | `beb449ec7174842f3a91a201614d5381484e2f1db1b9ef46e6ca92f084d5b813` |
| 本轮Web资产包 | `59daa933aa6a8e6aedffdb32e028d993032f14e35a16dacac400bdbb93653bb6` |

旧0.1.10二进制拒绝schema8，不能直接覆盖回去。专用fallback以 `050752d` 为基础，仅追加同一migration008/识别schema8、保留登录原子清hidden_at和设备列表过滤；版本注入 `0.1.10-schema8-compat / 050752d+schema8-compat`，未启用新删除路由/能力。其修补源码摘要和程序保留在本机忽略目录及服务端私有备份。

兼容回退在VM真实执行“候选隐藏→fallback同ID登录→候选列表可见且有效”，并在生产同机私有副本重开验证。部署失败分支经过独立静态复核，会恢复数据库/已知runtime侧车归属、原argv/旧Web、兼容二进制，核对health/hash/epoch，finally尝试恢复timer。未在正式服务上人为制造回退事故，不能宣称生产故障回退演练已完成。

如需回退：先停写，从上述私有备份使用schema8兼容fallback，撤销本轮drop-in并恢复旧Web，保留当前数据库、附件与epoch；启动后验证health、运行hash和原参数，恢复timer。**不能用升级前数据库覆盖当前写入。** 仅撤销Koril快照配置也不需要清库或旋转epoch。客户端Release、下载目录和PR/合并仍由维护者处理。
