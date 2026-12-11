# desktop 协作规范

存储重建设计以[客户端存储规范](../spec/client-storage.md)为准，目标待实施；v1 前不要求旧 ID/布局/格式兼容，但须保护实际数据、事务和安全状态。当前文档阶段不改功能代码，后续按[实施计划](../docs/client-storage-implementation.md)补接口、独立评审和目标端验证。

遵循 [全局规范](../AGENTS.md)，全部禁止事项适用于本目录。

版本统一遵循[发行规范](../spec/release-versioning.md)，以[唯一来源](../config/release.json)为准；本模块不独立递增发行版本。

- 前端归 desktop，不提前创建共享 Web 包；Rust 后端链接 core，UI 不实现同步逻辑。
- 托盘为首版必需；菜单可恢复窗口、创建笔记、同步和退出，不依赖 Linux 图标左键事件。
- 保存失败不误报完成；关闭隐藏与退出分别处理，托盘不可用时窗口必须可找回。
- Markdown 禁止危险 HTML/协议和外部图片自动加载，不能访问 Tauri 特权命令。
- 本地执行前端/Rust 检查，Windows/Linux 实测按任务范围记录；全局快捷键、分享、自启继续后置。维护者已授权 0.1.5 Windows 自动更新，按 spec/automatic-updates.md 实施；Linux DEB 应用内更新按 [0.3.2 发行契约](../spec/client-0.3.2.md)规划，当前文档阶段待实施；维护者已授权本轮 Ubuntu 24.04 VM 的 DEB 构建与测试，按实际结果记录。
