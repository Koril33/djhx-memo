# 0.2.15 Linux 切换笔记后光标绘制异常调查

日期：2026-12-10 至 2026-12-11。状态：维护者在 Ubuntu 虚拟机复现；同一虚拟机的隔离 v0.2.15 客户端也已通过鼠标切换复现，实测输入落点正确。绘制根因未定。归入 0.3.0 问题跟踪；TODO 另见[调查](todo-preview-0.2.15.md)。

## 1. 用户现象与分类

维护者提供两张 Linux 客户端截图：竖线可出现在第一行正文上方或偏离正文行的位置。补充确认版本为 v0.2.15，切换笔记会出现；直接打字仍插入原来预期位置。

这使“可见 caret 的绘制/失效刷新异常”成为优先方向，暂没有实际插入点跳到另一段正文的证据。不能只因截图就修改逻辑 selection、把光标强制移到开头或清空每篇笔记的选区缓存。用户截图和正文不复制入仓库。

## 2. 源码核对

- [Editor.svelte](../../desktop/src/Editor.svelte) 的 createDocument 未启用 CodeMirror `drawSelection()`，当前可见插入光标依赖 WebKitGTK 原生 caret；代码只配置 cm-content 的 padding/caretColor 等样式。
- 同组件在 documentId 变化时通过 DocumentStates.activate 选择新建/缓存的 EditorState，再 `view.setState(installed)` 并 dispatch scrollSnapshot/scrollIntoView，保留外层 EditorView。CodeMirror 本地锁定版本为 @codemirror/view 6.43.15；其 setState 会重建内部 DocView、处理已有焦点并 requestMeasure，并非只替换一段字符串。
- [document-states.ts](../../desktop/src/lib/document-states.ts) 缓存每篇的 state（含逻辑 selection）及滚动快照，最多两个非当前文档；正文/代次不符则不复用旧状态。[App.svelte](../../desktop/src/App.svelte) 的普通列表切换已走导航专用路径。
- 先前切换闪动实现 `e2b6884295320d3bcae412728af509eac3f78708` 为减少全局样式闪动保留 EditorView，但[既有验证](client-0.2.13-fix-validation.md)没有验收所有 Linux caret/焦点/系统输入法组合。与用户触发点有交集，尚无回退前后对照足以认定该提交是唯一引入点。

[CodeMirror 官方参考](https://codemirror.net/docs/ref/#view.drawSelection)说明 drawSelection 隐藏原生 selection/caret，改由覆盖元素绘制，也会增加布局成本；[选区说明](https://codemirror.net/examples/selection/)区分逻辑 anchor/head 与可见呈现。这支持把逻辑选区、DOM Range、视觉 caret 分开观测，不能据此直接宣称启用 drawSelection 已修复本项目。

## 3. 12 月 10 日原生验证

使用专用 Ubuntu 24.04 VM，GNOME/Wayland，WebKitGTK `2.52.6-0ubuntu0.24.04.2`。VM 原安装包为 0.2.11，未用它代替复现。取得[官方 v0.2.15 Linux 包](https://github.com/Koril33/djhx-memo/releases/tag/v0.2.15)，校验后仅解包到本轮专属目录，不安装/覆盖系统包。

- DEB：`djhx-memo-0.2.15-linux-amd64.deb`，9,250,812 字节。
- SHA-256：`64266c923581075ee98d508657d69c864d460b7d0ff440a0eb1e5fe21fb53a9b`，与发布资产 digest 一致。
- 通过独立 XDG_DATA_HOME/CONFIG_HOME/CACHE_HOME/STATE_HOME 启动，初始界面为 0 notes；只创建合成 A/B，没有登录或读取正式笔记。
- 使用真实 Tauri/WebKitGTK、AT-SPI 激活/聚焦及虚拟机键盘输入；截图来自虚拟机显示，不是浏览器 mock。Wayland 下 AT-SPI 鼠标注入没有驱动实际笔记切换，未把它计入已覆盖鼠标场景。

| 场景 | 本轮结果 |
|---|---|
| 编辑器保持焦点，通过 AT-SPI 激活列表 A/B，连续 6 次切换 | A 恢复 offset 22，B 恢复 offset 3，文本长度分别 69/9（含可访问尾部换行）；同一组内 editor 可访问对象不变 |
| 列表先取得焦点再激活 B | 编辑器未聚焦时 caretOffset=-1；再聚焦恢复 B 的 offset 3，观察到的光标与正文行对齐 |
| 第 6 次切至 B 后直接输入 Z | B 从 CURSOR_B 变为 CURZSOR_B，offset=4；切回 A 未插入 Z，offset 仍为 22 |
| 用户截图中“正文外的错误竖线” | 本轮稳定截图未复现；不因此否定用户报告或宣称不存在 |

本轮合成多行 fixture 通过快速逐键注入创建时发生过行序变化，因此使用最终实际保存内容作为 A 的固定样例，不拿注入流当精确正文 fixture。该现象未单独定位，不推导为用户的 caret 根因。后续精确复现应改用受控导入/一次粘贴并逐字核对 fixture。

原始本机证据位于忽略目录 `.local/s0-todo-research/`；VM 专属目录保存 switch-results.json/insertion-results.json，宿主保存初始/切换/聚焦截图。未取得 CodeMirror state 与 DOM Selection 的同帧三方测量，没有对截图像素、缩放或 p95 作定量断言。

## 4. 12 月 11 日鼠标复现与输入对照

维护者在同一台 Ubuntu 虚拟机的已安装客户端复现，截图显示第一行上方同时出现两条竖线。通过系统包管理器确认已安装版本为 0.2.15，WebKitGTK 仍为 `2.52.6-0ubuntu0.24.04.2`。VirtualBox 标题中的旧快照名不用于判断运行版本。

在同一个 GNOME/Wayland 会话中，使用前一轮解包的官方 0.2.15、独立 XDG 目录和专用会话总线并行运行隔离实例。用 VirtualBox 窗口把真实鼠标事件送入来宾，步骤和结果如下：

1. 在合成笔记 A 的第 3 行点击正文，再点击列表中的 B。一条光标状竖线出现在 B 第 1 行上方。AT-SPI 显示此时编辑器未聚焦。
2. 点击列表切回 A，竖线留在同一屏幕位置。再点击 A 第 5 行，来宾屏幕截图同时显示正文上方两条竖线及第 5 行的正常光标。
3. AT-SPI 显示编辑器已聚焦，插入偏移为 57。输入单个合成标记 `Z`，偏移变为 58，唯一正文差异为第 5 行 `A first line` → `A firstZ line`。

合成数据截图保存在本机忽略目录 `.local/s0-todo-research/`（`linux-mouse-repro-20261211.png`、`linux-mouse-double-caret-20261211.png`）。来宾截图也包含残影。上一轮 AT-SPI 激活列表没有覆盖真实鼠标触发的焦点变化和重绘时序。

## 5. 结论与下一步

在本次复现中，残影跨笔记留在同一屏幕位置，正文中还能出现独立的正常光标，实际输入与选区一致。结合源码，优先检查 WebKitGTK 原生光标在编辑器失焦、`setState` 和滚动测量前后的绘制与清理。具体故障点及有效修复仍未确定。

下一步按环境对齐后，以当前包与此前导航改动做只读/隔离对照：记录 CodeMirror selection.main、DOM Selection/Range 矩形、coordsAtPos、document.activeElement、滚动偏移和实际 caret 截图；分别覆盖编辑器保持焦点/列表夺焦、鼠标/键盘切换、A→B→A、长文档/换行/缩放、Wayland/X11、中文组合及窗口部分离屏。

可在仓库外原型对照“保留 native caret 并按正确时机恢复/测量”与“drawSelection 渲染 caret”。两者都须证明实际输入/选区/撤销不变、不抢焦点、不重新引入切换闪动，并检验 IME/辅助功能/布局成本。禁止以每次重建 EditorView、强制 focus、重置 selection 或轮询刷新光标作为未经验证的正式补丁。
