# android 协作规范

存储行为以[客户端存储规范](../spec/client-storage.md)为准。v1 前不要求旧 ID、布局或格式兼容，须保护实际数据、事务和安全状态。区分[实施计划](../docs/client-storage-implementation.md)、已实现行为和[逐版验证](../docs/releases/)。纯文档任务不改功能代码，后续改动按范围完成独立评审和目标端验证。

遵循 [全局规范](../AGENTS.md)，全部禁止事项适用于本目录。

版本统一遵循[发行规范](../spec/release-versioning.md)，以[唯一来源](../config/release.json)为准；本模块不独立递增发行版本。

- UI 与 WorkManager 共用 core 的协调器，不复制同步、版本与冲突规则。
- 优先保证中文输入、已提交内容持久性、未登录操作、前后台恢复和安全凭据适配；不承诺后台五秒同步。
- 仅按[系统接收与副本](../spec/client/note-transfer.md)接收系统分享和发出单篇副本，不扩大公开访问权限。
- 公共接口写 KDoc；工程建立后在本地运行格式、detekt、单元/绑定/必要仪器测试及 arm64 真机验收。
