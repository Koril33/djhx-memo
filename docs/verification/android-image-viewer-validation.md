# Android 笔记预览单图查看与另存为

基于 PR #62 合并后的 `2c74859`，未改变协议、schema、附件编码或已发布版本。行为见[附件契约](../../spec/attachments.md)。Compose 全屏对话框复用当前笔记的 core 对象授权；JPEG/PNG 原始编码字节指应用已清洗的附件，而非导入前的相册文件。导出不需要通用外部存储读写权限。

- Windows 宿主，使用项目现有双 ABI JNI 和绑定，执行 `testDebugUnitTest lintDebug assembleDebug assembleDebugAndroidTest`。44 项 JVM 测试通过（含缩放焦点、平移边界和恢复适配），Lint 与两套 Debug APK 构建成功。
- Android 15/API 35 x86_64 隔离 AVD，独立 QA 应用 ID。仪器用例 `ImageClipboardTest#openBothImagesZoomAndSave` 打开独占图、按返回回原预览，实际触屏点开行内缩略图；注入双指手势后用截图采样确认图像区域扩大。真实系统 DocumentsUI 先取消，再另存至下载目录；宿主读取生成的 PNG，SHA-256 与当前笔记授权附件摘要一致。初轮探针仅按可访问树找行内图未命中，改按实际渲染的合成色块定位并等待布局稳定后通过。
- 复验：在已装应用及其 instrumentation 的一次性 AVD 中运行 `adb shell am instrument -w -e isolatedImagePaste true -e class 'app.djhx.memo.ImageClipboardTest#openBothImagesZoomAndSave' <测试包>/androidx.test.runner.AndroidJUnitRunner`。成功时将 `viewer_filename` 对应的下载文件 SHA-256 与回执 `viewer_digest` 比较。
- 新增文件的定向 detekt 通过；全模块仍报告 18 个既有加权问题，不视为全绿。未测试物理 ARM64、第三方文档提供者中途写失败、JPEG 在真机另存、低内存与跨设备签名包升级。没有在个人笔记或生产账号做测试。
