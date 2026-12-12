# 0.2.13：Web 账号端加固与服务端边界

> 本页保存当时的发行范围与判断。现行行为见[主题规范](../../../spec/README.md)。

状态：已实现，验收与开放见 [0.2.13 验证记录](../../releases/0.2.13-validation.md)。本版以 Web 账号端为主，客户端三端代码仅图标/图片查看调整。客户端/core **0.2.13**、Android code28、core0.2.7、server **0.1.10**，协议 2、本机 schema7、服务端 schema7 不变。Web 首版范围、接口与账号态行为以 [web-client.md](../../../spec/web-client.md) 为唯一事实来源。

## 1. Web 账号端加固

0.2.12 交叉评审发现的三项阻断及若干差异已修复，语义已并入 [web-client.md](../../../spec/web-client.md) §4：

- 草稿按会话与 epoch 隔离；同页重登不覆盖旧稿，冲突改投副本原子迁移，读取不静默过期未确认稿。
- 删除/恢复/彻底删除逐项持久化回执并按原 `op_id` 核对；撤销只用已确认 rev；等待删除期间锁定对应笔记；永久拒绝停止自动重发。
- 浏览器严格校验写回执后才宣告已保存；分享创建/轮换绑定用户所见的笔记版本，结果未知禁用后续写。
- 列表/详情补全冲突来源；HTTPS 下 Cookie 断言 `SameSite=Strict`。

## 2. 服务端 0.1.10

- 纯文字 `/web-api/export` 校验唯一且匹配的 `X-Memo-Epoch`，发送阶段有独立写期限并释放查询槽。
- 无法在预算内安全生成图片搜索投影的笔记返回 `ATTACHMENT_INDEX_INCOMPLETE`(503, 可重试)，不当作不命中；详见 [error-codes.md](../../../spec/error-codes.md)。
- Web 附件路由沿用原生有界流式接收（`proxy_request_buffering off`、3 MiB、读期限），保留 Web Cookie 与会话绑定；样例见 [nginx-web.locations.conf](../../../server/deploy/nginx-web.locations.conf)。

## 3. 版本与开放边界

- Web 仍由实例显式开启（`--web-origin`/`--web-dir` + `/app/`、`/web-api/` 代理）。开启前须完成草稿保全、分享确认、丢失回执与三种浏览器引擎的时序验证；未开启的同一二进制不开放 Web 数据与认证路由。
- 本版不改变协议、迁移、本机/服务端 schema；服务端 schema7 迁移在 0.2.12 已交付，本版无新迁移。
- 发布、目录签名、官网部署与生产开放仍分别授权；Release draft 不自动公开或部署。
