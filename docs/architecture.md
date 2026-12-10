# v1 架构

## 0.3.0 存储目标（待实施）

[存储规范](../spec/client-storage.md)定义原生应用 ID `site.djhx.memo`，由平台解析数据/配置/状态/缓存根；core 管理数据集、JSON 登记、独立空间库、附件、一致备份与恢复，UI 仅发受控意图。设备绑定及安全状态不进入可移植偏好或普通备份。v1 前不要求旧 ID/目录兼容，保留真实数据与同步事务边界；阶段见[实施计划](client-storage-implementation.md)。下文既有架构和版本章节不代表该专项已实施。

## 模块与数据流

```text
Android Compose ── UniFFI ──┐
                           ├── Rust core ── HTTPS JSON / SSE ── Go server
Windows/Linux Tauri ────────┘       │                              │
       │                       本地 SQLite                  权威 SQLite WAL
  Svelte / CodeMirror
```

UI 展示与平台适配留在各客户端；本地写入、搜索、outbox 和客户端同步状态机只在 core 实现。服务端校验权限、分配版本/序号、裁决冲突并保留不可变变化日志。共同规则由 spec 定义、跨语言一致性场景验证，不声称全部服务端业务也在 Rust 中执行。

本机空间没有服务端依赖。账号空间的本地 SQLite 是读写入口，服务器是同步后的权威副本。凭据服务通过平台适配接口提供，笔记正文不交给 WebView 直接访问数据库。

## 目录边界

- `core/`：Rust 库、迁移、协议客户端、同步协调器、UniFFI 接口和测试。
- `server/`：Go 服务、管理命令、迁移、HTTP/SSE 和授权测试。
- `android/`：Compose UI、生命周期、WorkManager 与安全凭据适配。
- `desktop/`：Tauri Rust 包装及本地 Svelte/Vite/TypeScript 前端，托盘与文件集成。
- `web/`：既有同源账号客户端，浏览器偏好、IndexedDB 草稿/回执与 Cookie 会话按[Web 契约](../spec/web-client.md)管理，不使用原生数据目录。
- `apple/`：继续暂缓，不创建客户端工程。
- `spec/`：唯一行为契约；`docs/`：实现理由和验证/运维指南。

现有 Web 复用部分 desktop 的图标、文案和平台无关偏好代码，但各端持久化适配分离。0.3.0 不增加共享前端包或 WASM；修改共用模块时须回归 Web，不能把桌面文件系统依赖带入浏览器。

## 持久性与并发

SQLite 写入、索引和同步状态有明确事务边界；本地每空间一个协调器，同笔记最多一个冻结待确认操作。桌面使用单实例策略。Android 前后台协调器复用或通过锁串行访问，同一数据库不能由两个引擎互相覆盖。

网络不在数据库写事务中长时间等待。SSE 更新信号在服务端提交后发出，丢失由 Pull 补偿。服务端 v1 单实例运行，数据库位于持久本地磁盘，不引入多副本写入或共享网络文件系统。

schema 版本、API 版本和恢复 epoch 各司其职，不能用一个数字兼任。具体行为见 [数据模型](../spec/data-model.md) 与 [同步协议](../spec/sync-protocol.md)。

## 应用发行更新（0.1.5）

Windows/Android 通过独立 UpdateService 读取公开签名目录、限量下载和验证资产，不复用账号 HTTP 对象，不触及 note/outbox 规则。原生安装适配器先等待 UI 保存与 core 安装屏障；屏障覆盖普通调用、同步及 SSE 应用路径，取消恢复原工作。数据 schema / 协议保持不变。行为见[自动更新规范](../spec/automatic-updates.md)，签名与跨主机发布见[说明](update-publishing.md)。Linux 安装仍待后续实施。
