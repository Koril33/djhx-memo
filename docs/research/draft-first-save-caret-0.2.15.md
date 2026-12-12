# 0.2.15 新建笔记首次保存后光标回到开头

2026-12-11 的调查使用合成笔记在 Ubuntu 和 Windows 原生客户端复现并定位了代码原因。维护者报告中文、英文、本机和账号空间均可触发。当时的独立实测覆盖两端本机空间的英文输入。后续修复见 [0.3.3 规范](../../spec/client-0.3.3.md)和[验证记录](../releases/0.3.3-validation.md)。

## 复现与对照

1. 在本机空间新建空白草稿，点击正文，输入 `test`。等待它出现在笔记列表。
2. 保持编辑器焦点，直接输入 `Z`。实际得到 `Ztest`，预期为 `testZ`。
3. 已建成的同一篇笔记继续输入，在两次输入之间等一次自动保存。Ubuntu 对照中，文本由 `Ztest` 经 `ZQtest` 变成 `ZQRtest`，偏移依次为 1、2、3。

Ubuntu 使用校验过的官方 0.2.15 DEB 解包和独立 XDG 目录，GNOME/Wayland、WebKitGTK 2.52.6。真实虚拟机键盘输入配合 AT-SPI 观测表明，`test` 初次输入后偏移为 4，约 350 ms 后正文仍为 `test`、编辑器仍聚焦，偏移变为 0。下一次输入确实落在开头。Windows 使用此前隔离标识的 0.2.15 源码构建，通过 WebView2 的无障碍树核对插入结果也是 `Ztest`。

上一个 Linux BUG 的残影实验中，错误竖线可留在正文上方，实际选区和输入落点正确。此次偏移和实际落点都变了，两项需要分别修复。[Linux 残影调查](linux-caret-0.2.15.md)

## 代码原因

1. 在 [EditorSession.edit](../../desktop/src/lib/editor-session.ts#L72) 输入后，自动保存以 300 ms 防抖、1 s 上界提交。草稿首次走 `create`；[保存回执](../../desktop/src/lib/editor-session.ts#L189) 将 `this.note` 从 null 更新为 core 返回的笔记，并保留现有编辑缓冲。
2. [桌面 App 的 Editor 参数](../../desktop/src/App.svelte#L2461) 把 `documentId` 从 `profile:draft` 改成 `profile:<note-id>`。编排没有打开另一篇笔记，但缓存看到的是一个新键。
3. [DocumentStates.activate](../../desktop/src/lib/document-states.ts#L16) 没有新键的历史，返回 null；原草稿为不可缓存状态。[Editor.svelte](../../desktop/src/Editor.svelte#L500) 新建只指定正文的 EditorState，再调用 `view.setState`。默认选区为 0，并且会重建撤销历史；失焦并不是出现此问题的前提。
4. 本机和账号空间走同一套桌面会话、首次创建回执和文档键计算。代码路径能解释两个空间的报告；本轮没有登录测试账号实测。已有笔记的常规保存只改变 generation，文档键保持不变。

## 修复和验证方案

在桌面将“同一草稿成功获得笔记 ID”建模为当前编辑状态的改键。由会话层在当前草稿的首次成功创建回执上明确标识此次转换，关联 profile、当前打开的草稿身份和返回的新笔记 ID；新开草稿分配独立身份。缓存层只在这些条件与当前编辑器匹配时采用新键、更新 generation 和可缓存状态，保留当前 EditorState 和滚动快照，跳过此次 `setState`。首次创建返回较早的提交快照时，以当前仍在编辑的正文为准，不覆盖回执等待期间输入的内容。

继续按真实笔记 ID 缓存已保存文档，并保留实际切换、关闭、切空间和恢复副本的原有隔离。不能以相同正文推断同一笔记，也不能通过强制光标到末尾掩盖选区和撤销历史丢失。Linux 的 `drawSelection()` 会按当前逻辑选区绘制，本问题需要先保留该选区。

实施时补一个跨回执与缓存的回归，覆盖首次保存保留非末尾选区和撤销历史、等待回执时继续打字、失败重试幂等回执、连开两个草稿、相同正文的两篇笔记切换。再用 Windows/Linux 原生客户端验证本机/账号空间、普通英文输入、中文 IME 组合后提交，以及已有笔记保存对照。现有 `editor-session`、`document-states` 两组 22 项测试在调查基线通过，未覆盖这个首次回执与组件参数联动的缺口。
