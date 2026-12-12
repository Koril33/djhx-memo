# desktop 协作规范

存储行为以[客户端存储规范](../spec/client-storage.md)为准。v1 前不要求旧 ID、布局或格式兼容，须保护实际数据、事务和安全状态。区分[实施计划](../docs/client-storage-implementation.md)、已实现行为和[逐版验证](../docs/releases/)。纯文档任务不改功能代码，后续改动按范围完成独立评审和目标端验证。

遵循 [全局规范](../AGENTS.md)，全部禁止事项适用于本目录。

版本统一遵循[发行规范](../spec/release-versioning.md)，以[唯一来源](../config/release.json)为准；本模块不独立递增发行版本。

- 前端归 desktop，不提前创建共享 Web 包；Rust 后端链接 core，UI 不实现同步逻辑。
- 托盘为首版必需；菜单可恢复窗口、创建笔记、同步和退出，不依赖 Linux 图标左键事件。
- 保存失败不误报完成；关闭隐藏与退出分别处理，托盘不可用时窗口必须可找回。
- Markdown 禁止危险 HTML/协议和外部图片自动加载，不能访问 Tauri 特权命令。
- 本地执行前端与 Rust 检查，Windows/Linux 实测按任务授权和实际结果记录。全局快捷键、系统分享、自启继续后置。Windows 更新按[自动更新](../spec/automatic-updates.md)，Linux DEB 更新按[系统授权安装](../spec/linux-deb-updates.md)实施和验收。历史版本的测试授权不自动沿用。
