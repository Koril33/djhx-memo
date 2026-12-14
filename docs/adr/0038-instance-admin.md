# ADR-0038 实例管理与数据服务的边界

分支设计。保留单个 Go 服务，使用标准库嵌入静态管理页和原生浏览器模块，不引入运行时依赖或单独的 Node 服务。站长身份独立于笔记账号。复用现有 Argon2id、SQLite 迁移与服务端事务，沿用原有许可证与锁定版本。使用同一实例库让账号暂停、设备吊销和审计共享提交边界。代价是服务端 schema 升级需要迁移审批，恢复旧库也会回退站长身份和策略。

默认不提供管理路由。站点显式指定管理来源，推荐独立 HTTPS 主机和网络访问控制。为无域名的自建环境支持管理专用 HTTP IP 来源，无法防御网络监听和主动篡改。HTTP 会话避免跨端口共享 Cookie，不降低笔记端 HTTPS 要求。参考 [OWASP 管理入口](https://cheatsheetseries.owasp.org/cheatsheets/REST_Security_Cheat_Sheet.html#management-endpoints)和[同源防护](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)。

主机仍管理监听、路径、信任、离线作业及部署。管理页只使用固定动作，禁止把参数交给 shell。所有运行时设置保留来源及生效范围。运行时内存记录有界指标，重启清空。详情见[实例管理契约](../../spec/instance-admin.md)。

## 第二轮补充

欢迎页用 Go html/template 和本地静态资源，仅在绑定来源提供。公开名称与内部名称分开。通知使用 Go 标准库实现 SMTP 和 HTTPS，连接时核实 DNS 解析结果，保持 TLS 主机校验。每次请求都使用独立超时，数据库事务不跨网络等待。频道设置和投递状态随迁移 010 存储，不能将数据库或备份交给非授权人员。新恢复代次禁止默认向旧目标投递。
