# Linux 编辑器选区回归

行为依据见[Linux 光标绘制](../../spec/client/editor.md#linux-光标绘制)。本项计划随下一次发行交付，候选安装包仍待验收。

## 原因与改动

0.3.6 的原生 Linux 编辑器启用 CodeMirror `drawSelection()`，用于避免 WebKitGTK 在切换笔记后残留插入光标。跨行选择时，CodeMirror 按内容框计算矩形边界，只扣除行元素的内边距。内容框两侧各 24 px 的内边距和短行末尾的空白也被涂上了选区底色。Windows 和 Web 未启用这层绘制。

[修复](../../desktop/src/lib/drawn-selection.ts)保留自绘光标。编辑器把真实选区与可见文档范围求交，用 CSS 自定义高亮显示文字，用 CodeMirror 的行尾坐标绘制宽 0.42 em 的选中换行符。仅当文字范围映射成功时隐藏原选区背景。缺少高亮接口时保留原背景，因此旧内核上仍可能看到整行底色。

## 可重复检查

从仓库根目录按锁文件安装 `desktop` 和 `web` 的依赖。浏览器专项复用 [Web 的 Playwright 测试工具](../adr/0026-web-client.md)，使用桌面端锁定的 CodeMirror 实例。首次使用按 [Web README](../../web/README.md) 准备 Chromium 和 WebKit。

```sh
bash scripts/validate-local.sh desktop
bash scripts/validate-local.sh web
node desktop/scripts/check-selection-browser.mjs
```

[单元测试](../../desktop/src/lib/drawn-selection.test.ts)覆盖正反向端点、可见区间裁剪、空格、空行和长段落。[浏览器专项](../../desktop/scripts/check-selection-browser.mjs)检查实际 DOM 范围、换行标记的位置与颜色、软折行、多实例隔离、切换文档、销毁和缺少高亮接口时的回退。

## 2026-12-13 分支验证

基线为 `502d40b`，实现提交为 `a616207`。在 Windows 上使用 Node 24.22.3、npm 11.19.1、Cargo 1.99.1。上述命令及桌面端 `npm run format:check`、`npm run lint` 均通过。桌面端通过 117 项单元测试，Web 通过 10 项。Chromium 和 WebKit 的自定义高亮、回退共四组通过。

虚拟机使用 Ubuntu 24.04.3 和 WebKitGTK 2.52.6，在 Xvfb 和嵌套 GNOME Wayland 会话中加载本分支的桌面生产构建。测试入口用内存数据模拟 Tauri 调用，使用合成笔记。窗口为 1220 × 800，字体为 15 px。以下坐标相对编辑区截图左边缘，包含左右端点，只用于该测试布局。

| 检查 | 结果 |
| --- | --- |
| 跨行选择中间一行的四个汉字和换行符 | 0.3.6 基线从 x=54 涂到 861。修复后，两个显示环境的深浅主题均为 x=78 到 143，其中换行标记为 x=138 到 143。单独选空行时标记宽 6 px |
| 源码及分屏、正反拖选、复制、输入和撤销 | X11 深浅主题各 12 项通过，Wayland 各 8 项通过。选区失焦、切换笔记再返回时文字高亮保留，三轮切换未发现顶部光标残影 |
| X11 大笔记及中文输入 | 2,600 行全选，滚动前后复制均与原文 145,599 字节逐字节相同。IBus 智能拼音插入、替换选区及各自撤销均通过 |
| X11 模拟缺少 `Highlight` | 原选区背景可见，12 项复制与编辑检查通过。未实测旧版 WebKitGTK |
| Windows WebView2 158.0.4370.61 | 隔离窗口模拟焦点，深浅主题正反向 DOM 选区内容均匹配，未启用 Linux 绘制层 |

## 候选安装包验收

1. 在 X11 和 Wayland 记录候选包版本、校验和、系统和 WebKitGTK 版本。分别切换深浅主题、源码和分屏。准备含短行、自动折行、空行、行尾空格和 Markdown 标记的合成笔记。
2. 从首行中间拖到末行中间，再反向拖选。检查左右内边距、尾部空白和未选字符无底色。用 Shift 加方向键单选换行，检查短标记与复制结果。缩放窗口，核对软折行处没有额外标记。
3. 全选长文并滚动，失焦后切换笔记再返回。确认选区、滚动位置和复制结果，检查编辑区上方无残留光标。用中文输入法替换选区并撤销，确认原文和编辑位置恢复。
4. Windows 候选包复查原生选择。把实际结果和未覆盖项写入[对应发行记录](../releases/)。本次未构建或签名新安装包，未执行覆盖升级或完整设备矩阵。
