# 0.2.15 TODO 对齐与预览勾选闪动调查

日期：2026-12-10。调查基线 `971fa8d`（存储文档分支，产品源码与当时 main 基线一致），源码发行 0.2.15。本轮仅调查、记录与修复建议，归入 0.3.0 计划；不修改功能代码/版本，不宣称 BUG 已修复。Linux 光标另见[专项调查](linux-caret-0.2.15.md)。

## 1. 复现环境与证据边界

使用当前源码构建 Windows 原生 Tauri/WebView2 debug 包，单独 identifier `app.djhx.memo.todo-probe-20261210`、专属用户目录和纯合成笔记，未操作正式客户端的个人笔记。构建命令为 `npm ci --ignore-scripts --prefix desktop`，再以隔离 CARGO_TARGET_DIR 和临时 Tauri config 执行 `npm run tauri -- build --debug --no-bundle --config <probe-config>`，构建成功。这是原有产品基线构建，不含新存储/age 实现。

Windows 10 专用 VM 已通过 SSH 启动实验进程，但它处于 Session 0；不能称为该 VM 的交互 GUI 验证。调试端口/转发命令曾被自动审批拒绝，本轮没有重试该路径或据此声称取得 DOM/导航观测；随后使用宿主原生隔离包和 Computer Use 获取真实界面/可访问树。两种证据分别记录，没有用后台进程存活代替 GUI 验收。

临时证据在忽略目录 `.local/s0-todo-research/`，包含 `todo-busy.uia.txt`、`todo-after.uia.txt` 和隔离构建输出；不提交用户截图、个人正文或系统访问密钥。未做逐帧量化、p95、浏览器导航跟踪，未在 Linux/Android 验收 TODO 表现。

复现正文：

```markdown
TODO S0 tight-list probe

- [ ] 中文任务 A：检查勾选框与文字的基线
- [x] Task B: check baseline
- [ ] **任务 C**：带强调的长文本测试换行与任务框对齐

Literal example: - []
```

标准 GFM 任务是 `- [ ]` / `- [x]`；字面 `- []` 不构成任务。用户首张截图使用的正确任务语法确实有问题，不能用该语法差异解释掉 BUG。

## 2. BUG 1：框与文字错位

**已在 Windows 原生分屏预览复现。** 任务框视觉中心低于同一行文字中心，已完成/未完成和中英文行都可见，用户截图与隔离样例表现一致。

[桌面样式](../../desktop/src/style.css)的 `.task-check/.task-static` 使用 inline-grid、36px 点击盒、20px 视觉框、负 margin，并固定 `vertical-align:-12px`。这套布局把点击热区、内联基线和视觉框绑在一起；它没有按当前行高/字体建立居中关系。带 SVG 的已勾选按钮与空按钮还可能有不同的内联固有基线，单纯改变一个像素值不足以覆盖换行和状态。

建议后续将任务项的布局与点击热区分离，让框与第一行文字在明确的行布局内对齐；保留足够点击尺寸，验证中文/英文、选中/未选中、强调、长文本换行、嵌套列表、不同字号和窄窗口。当前未制作或合并 CSS 修正，具体实现需用原生界面复核。

## 3. BUG 2：点击任务引发短暂闪动

**已复现，并捕获过渡状态。** 点击第一个任务后源码变为 `[x]`；同一次界面观察中，新建、选择、刷新、搜索及列表等无关按钮变 disabled，预览任务从 settable 的 checkbox 变为不可交互元素。下一稳定观察中按钮重新启用，任务变为“取消完成”，预览子元素身份已更换，编辑器/预览外壳仍存在。

静态调用链与观察一致：

1. [App.svelte](../../desktop/src/App.svelte) 的 `onPreviewClick` 通过全局 `run` 执行 flush、快照校验、core `toggle_task`、`editor.acceptRemote(result)` 和 `refreshState(true)`。
2. `run` 短暂设置全局 busy；readOnly 随之变化。样式中 `button:disabled` 透明度变化使无关控件一起变淡。
3. 预览 `renderMarkdown(...,!readOnly)` 在 busy 时输出 `.task-static`，结束后输出 `.task-check`；`{@html preview}` 重新安装预览内容，正文/代次变化还会再触发渲染。

这可以解释“像刷新一样”的视觉变化，但没有证据表明整个 WebView 导航重载。本次任务路径是 `acceptRemote`，并非 `editor.open` 或普通笔记切换的 Editor 组件重挂载。

先前[笔记切换调查](note-switch-flash-0.2.13.md)已识别全局 busy 与 keyed Editor 两个根因，后续实现提交 `e2b6884295320d3bcae412728af509eac3f78708` 将导航改为局部状态并保留 EditorView；实际覆盖见[实施验证](client-0.2.13-fix-validation.md)。当时未验收预览任务入口，任务仍调用全局 run，因此不应把当前问题认定为之前笔记切换修复失效。

建议后续给预览任务独立的在途状态/同一文档栅栏，保留 flush、IME、profile/note/document generation/sourceVersion 校验和冲突处理；只阻止必要的重复点击，不让一次任务更新改变整个预览的交互结构。还需控制预览更新的焦点/滚动及 DOM 替换范围，不能直接移除 readOnly/快照守卫来掩盖闪动。

## 4. 额外发现：松散列表任务退化为只读并残留项目符号

在第三个任务后加空行，再接 `- [] D: literal empty brackets`，整个列表成为 loose list。原生可访问树里的前三个任务不再 settable，点击无效，项目符号也出现。移走该普通列表项、将字面示例改为段落后，前三个任务立即恢复可交互。

[markdown.ts](../../desktop/src/lib/markdown.ts) 的 locateTasks 只在 `item.tokens` 直接查 checkbox；loose list 的 checkbox 位于 paragraph 的子 tokens 中，未取得 sourceLine，renderer 输出 task-static。样式去项目符号又只匹配直接子 `.task-check/.task-static`，未覆盖段落包裹的任务。

这是与基线错位不同的可复现结构问题，应纳入后续同批修复和回归：tight/loose、嵌套、连续段落、重复正文的 sourceLine 映射与只读场景。不能通过把 loose list 强制改写为 tight list 或按文字搜索定位任务来解决。

## 5. 后续实施验证

本轮没有改 BUG 功能代码。后续先明确目标行为，再验证 Windows/Linux 两种 WebView 与 Android 原生渲染的实际差异；不能将桌面 CSS 根因直接归到 Android。关键场景包括连续勾选、切换笔记/账号、保存失败、组合输入、同步并发、窄窗/换行、松散/嵌套列表、只读恢复空间、焦点/滚动及旧快照点击拒绝。Linux 光标问题独立调查，不能因为都发生在编辑界面就认定为同一根因。
