# 一致性场景

| 范围 | 输入与断言 |
|---|---|
| 同步、冲突、回执、首次初始化 | [场景表](scenarios.md) · [同步夹具](fixtures.json) |
| 图片解析、传输与回收 | [附件场景](attachments.md) · [引用夹具](attachment-references.json) · [图片夹具](attachment-images.json) |
| 隐藏已吊销设备记录 | [设备夹具](device-removal.json) |

每例使用独立数据库。适配器将符号账号、笔记和操作映射到有效 UUID。
服务端断言权威版本、变化日志、账号隔离和幂等性。core 断言本地持久化、冻结操作、游标与恢复。联调使用真实 HTTP 和独立的本地数据库。
故障用受控屏障或事务注入触发。平台输入法、托盘和安装交接由对应平台验证。

运行方式与实测记录见[验证指南](../../docs/validation.md)。
