# 0.3.2 实施交叉评审

本次评审针对 0.3.2 候选代码。core 更新目录、Linux 安装助手和桌面编辑器由不同协作者实施，交叉检查特权交接、进程中断、目录推广及编辑焦点。对应需求见[客户端契约](../../spec/client-0.3.2.md)与[验收矩阵](../client-0.3.2-development.md)。

## 应用内更新与包管理

| 评审发现 | 修正与复核 |
|---|---|
| 授权期间，目录可能撤回或替换用户刚刚确认的包。自动检查也可能在点按钮前后换掉设置页显示的候选。 | 前端传递确认时的版本和 SHA-256。桌面先在线刷新并对比身份；系统认证返回后再次刷新，复验缓存并交接本次签名信封。特权端使用编译时信任根、自己的序号与载荷摘要再验一次。 |
| 辅助程序异常退出后 APT 仍可能写包。仅观察辅助程序的锁与旧版本号，可能过早恢复编辑或开始另一次安装。两个首次启动的助手也可能竞争初始化防回放状态。 | 首次使用时一次性公布已完整初始化的状态目录。APT 继承安装锁，特权端在提交前持久记录交接，恢复时检查实际的 dpkg 前端锁和数据库锁。普通进程先区分事务运行中、旧版完整、目标已配置与不确定状态，再决定能否写入。 |
| 不支持应用内更新的发行版仍需要正常打开笔记。在 dpkg 使用带架构的包名时，检查包归属也可能误判。 | 新事务限定于通过平台、版本和包归属检查的正式安装。没有本机尝试记录时，全局恢复检查限定到适用系统；已有尝试记录须先核实。包归属识别两种 dpkg 输出。 |

复核覆盖固定 PolicyKit action、活动会话管理员认证、禁用文本密码回退、定长管道、独立暂存、包身份、APT 锁内计划复核和正式 DEB 中的文件权限。Ubuntu 24.04 上 APT 2.8.3 实际给出 v2 计划、归档及配置动作，拒绝计划时停在解包之前。检查使用发行版的 dpkg 1.22.6ubuntu6.6、pkexec 124-2ubuntu1.24.04.4 和 acl 2.3.2-1build1.1。[桌面适配](../../desktop/src-tauri/src/update/linux.rs) · [core 校验](../../core/src/update_catalog/linux_deb.rs) · [安装助手](../../core/src/bin/install-deb/linux.rs) · [管道与计划](../../core/src/bin/install-deb/protocol.rs) · [PolicyKit 策略](../../desktop/src-tauri/linux/site.djhx.memo.install-deb.policy) · [构建入口](../../desktop/scripts/build-deb-helper.sh) · [制品检查](../../scripts/release-artifacts.py)

## 签名目录与推广

Windows 上的候选校验器实际接受官网序号 27 的双目标签名目录。另取 v0.3.1 标签的 core，使用隔离测试公钥，并把目录与制品的传输地址接到本机 HTTP 测试服务。旧版 Windows、Android 适配器均从三目标签名目录选中自己的 0.3.2 条目，下载各自的合成制品到达 ready。Windows 包签名另验通过。该组覆盖旧 core 的候选选择与下载，Android 系统证书检查和客户端覆盖安装归入设备验收。[签名目录](../../core/src/update_catalog.rs) · [离线校验器](../../core/src/bin/validate-update-catalog.rs)

在 Ubuntu 24.04 amd64 的临时目录单独编译当前 Rust release 校验器，用临时公钥替换隔离源码的目录和包信任根。由真实的 `Controller.validate_catalog` 调用这个可执行文件。测试包使用 `dpkg-deb --build --root-owner-group` 生成，包含控制文件和一份说明。正确样本为 `djhx-memo 0.3.2 amd64`，596 字节，SHA-256 为 `3fff71f657a8b5f409d0109958218bdca5246ad3b5320973fdd468f8315bb4c0`。Windows 使用附测试包签名的合成字节，Android 使用目录绑定的合成字节。以下序号仅属于本次隔离目录。[生产控制器](../../scripts/deploy/controller.py) · [控制器回归](../../scripts/tests/test_deployment.py)

| 隔离输入 | 实际结果 |
|---|---|
| 序号 100，0.3.1 双目标冻结包 | 整份通过。逐次改动 Windows、Android 各一字节，两次均返回 `UPDATE_PACKAGE`，控制器停止。恢复原字节后再次通过。 |
| 序号 101，0.3.2 三目标冻结包 | 整份通过。分别改动 Windows、Android、DEB 各一字节而保持文件长度，三次均返回 `UPDATE_PACKAGE`，控制器停止。恢复原字节后再次通过。 |
| 序号 102，签名、长度和摘要均正确，但 DEB 内架构为 `all` | 重新读取控制字段后返回 `UPDATE_PACKAGE`，控制器停止。 |
| 序号 103，0.3.2 目录缺少 Linux 目标 | 校验器返回 `UPDATE_UNAVAILABLE`，控制器停止。 |
| 序号 104，三个目标齐全，但本次 Linux 版本已在 `withdrawn` 中 | 评审复现原控制器放行。修正后，正式发行控制器返回 `CATALOG_TARGET_WITHDRAWN`。单独调用校验器仍可验证该签名目录和已撤回 DEB 的历史字节。 |

上述修正约束 0.3.2 起发行冻结包中的当前目标。控制器的 48 项 Linux 测试全部通过，覆盖三个当前目标各自被撤回、保留以前版本的撤回项、旧双目标发行恢复。安装助手实施者另行复查了控制器约束与回归断言。后续独立撤回继续使用更高序号。[自动部署契约](../../spec/automated-release-deployment.md)

## 新建草稿与选区

同一 Chromium 测试使用实际桌面 Svelte 界面和隔离的原生接口，先挂起合成笔记的保存，再依次按 Ctrl+N、Ctrl+F。修正前，保存放行后 `memo-find-input` 失焦，旧文档已保存，界面却切到空草稿。修正后焦点和文档均留在查找框所在笔记。另测托盘激活回执到达前按 Ctrl+F，回执抵达后查找框仍保有焦点。连续两个托盘请求只发出最新一次原生激活；成功交付的草稿正文可直接输入。[新建入口](../../desktop/src/App.svelte) · [聚焦请求](../../desktop/src/lib/draft-focus.ts) · [窗口激活](../../desktop/src-tauri/src/main.rs)

Linux 的非空选区仅清除活动行底色，原有 CodeMirror 自绘光标与选择、历史和滚动继续由编辑器管理。代码核对了选择折叠、相同范围反向选择以及 Windows/Web 共用组件的开关。Ubuntu WebKitGTK/X11 使用系统剪贴板实测的明暗主题、源码和分屏结果见[候选验证](../releases/0.3.2-validation.md)。[选区绘制](../../desktop/src/lib/drawn-selection.ts) · [偏移回归](../../desktop/src/lib/drawn-selection.test.ts) · [编辑器](../../desktop/src/Editor.svelte)

### Wayland 托盘恢复复审

在已选笔记的预览页隐藏窗口后，通过托盘「新建笔记」恢复时，Ubuntu 24.04 的 WebKitGTK 2.52.6 会在通知无障碍服务选区变化时终止渲染进程。从托盘先打开原预览、再点加号可以成功。独立复核者按本机 WebKit build-id 和 ELF 符号表解算调用栈，确认触发点在恢复绘制与选区通知的交界处。

修复提交 `7e63d34` 在 Linux 收到原生激活回执后等待原页面完成一次可见绘制，并再次检查页面仍在前台、请求仍拥有原空间和文档。用户移走焦点、再次隐藏、切换文档或等待超过五秒均可放弃这次新建。Windows 保留已通过系统中文输入法验收的激活顺序。独立复核覆盖旧回执、停帧、延迟激活与可见性变化。最终候选在曾稳定复现的 GNOME 克隆从真实托盘新建七次，原进程存活，每次首键只产生一条预期笔记。[焦点协调](../../desktop/src/lib/draft-focus.ts) · [回归测试](../../desktop/src/lib/draft-focus.test.ts) · [实机验收](../releases/0.3.2-validation.md)

## 检查边界

Windows 上的 core 更新专项 21 项通过，Ubuntu 24.04 release 构建的同组专项 22 项通过，后者包含系统 dpkg-deb 读取真实未安装包的校验。core 全量测试以两个并行线程重跑，126 项库测试和 3 项助手测试通过，保留 1 项专项性能测试和 15 项 Linux 服务端联调测试的默认忽略标记。首次默认并行运行有一项 SSE 时序测试超时，单独复跑及上述全量重跑均通过。`cargo fmt --check` 和 all-targets Clippy 通过。虚拟机测试使用合成资料和隔离签名目录。正式签名、制品身份、生产工具安装及推广均以[发行验收记录](../releases/0.3.2-validation.md)为准。
