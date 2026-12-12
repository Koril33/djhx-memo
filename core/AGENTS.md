# core 协作规范

存储行为以[客户端存储规范](../spec/client-storage.md)为准。v1 前不要求旧 ID、布局或格式兼容，须保护实际数据、事务和安全状态。区分[实施计划](../docs/client-storage-implementation.md)、已实现行为和[逐版验证](../docs/releases/)。纯文档任务不改功能代码，后续改动按范围完成独立评审和目标端验证。

遵循 [全局规范](../AGENTS.md)，全部禁止事项适用于本目录。

版本统一遵循[发行规范](../spec/release-versioning.md)，以[唯一来源](../config/release.json)为准；本模块不独立递增发行版本。

- 依 [同步协议](../spec/sync-protocol.md) 保存不可变待发快照、draft_base_rev 和更高本地代次；不得仅以 dirty 标记确认同步。
- UI 事件、网络操作和数据库事务有明确线程边界；兼容 Android/Windows/Linux，不依赖专有路径。
- Pull 更新 shadow 不得改变未同步编辑基准；确认旧代次不能清除新输入。
- 公开接口写 Rust 文档，crate 初始化时开启 missing_docs 检查。
- 工程初始化后本地运行格式、clippy、有效测试和 [一致性场景](../spec/conformance/scenarios.md)；同步和迁移变更需交叉评审。CI/CD 统一走 GitHub Actions（见 [ADR-0017](../docs/adr/0017-github-actions-ci.md)），本目录检查以本地 `bash scripts/validate-local.sh core` 为快速反馈入口。
