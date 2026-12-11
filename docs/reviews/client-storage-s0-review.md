# 0.3.0 存储 S0 独立交叉评审

日期：2026-12-10。范围是现有 `codex/storage-design-0.3.0` 分支的文档及声明式 Schema/样例，基线 `971fa8d`；不修改功能代码、生产依赖/锁、版本元数据，不发布。前轮上层设计评审仍见[原记录](client-storage-0.3.0-review.md)。

## 评审方式与结论

主代理细化后，三个独立只读评审代理分别检查格式/归档/身份与事务、平台/接口/恢复、依赖/许可/资源预算。评审者没有共同编写初稿或代替主代理修订；主代理处理发现项后各自复核，最终均确认本轮文档问题闭合，未发现新的阻断项。格式与平台评审另经收尾复核确认分页、上层白名单和救援 UI 表述。代理任务为 `s0_format_reviewer`、`s0_platform_reviewer`、`s0_dependency_reviewer`。

交付：[格式与事务](../../spec/client-storage-s0.md)、[原生接口](../../spec/client-storage-api.md)、[Schema](../../spec/schemas/client-storage-v1.schema.json)、[结构样例](../../spec/schemas/client-storage-v1.examples.json)、[ADR-0031](../adr/0031-storage-contract-dependencies.md)。S0 完成仅指文档及声明式校验，不代表 S1–S7 已实现或设备验收通过。

## 发现与处理

| 项 | 级别 | 问题与最终处理 |
|---|---|---|
| 01 | P1 | SAF 事务不能保存 URI/输出证据：增加 OutputCommit，持久化实际目标/提供者身份、backup/task/dataset、长度/hash、完整性及发布阶段，物理完成后中断可读回补登记 |
| 02 | P1 | 三文件提交权威含糊：locations.json 内嵌完整登记，单文件 CAS 替换是唯一定位提交点；事务 phase 仅记账，datasets 只作查询投影，启动先恢复再开放写入 |
| 03 | P1 | 恢复确认先于完整验证：先 validate_backup 完整认证到 EOF 并固定私有快照/报告，再 prepare 展示并确认；restore 只消费同一 verified_archive 能力 |
| 04 | P2 | 重启/响应丢失后的重复 start 可能先被过期计划拒绝：先查 request_id 持久回执，核对原计划/摘要；补 lookup，不重复副作用 |
| 05 | P2 | 结果/报告与能力生命周期缺口：规定 results/reports 文件角色，持久能力为空；查询可新发只读能力，补 read_report 的 4 MiB 例外与输出打开接口 |
| 06 | P2 | 普通更新与 Android 安装恢复无结构：新增 UpdateState，记录安全锚副本、检查/延后/尝试、会话/兼容 URI/回调及受限缓存引用，不授予安装权限 |
| 07 | P2 | 参数表落后 Schema：统一任务 target/secret 能力与 credentials_clear.scope 参数 |
| 08 | P2 | 迁移聚合 hash 不确定：固定 version 升序、无前导零十进制及小写 checksum、末行 LF 的 UTF-8 SHA-256，不含执行时间 |
| 09 | P2 | 清秘密 all 范围不清：限定当前 context/dataset 的单一秘密组，one/all 的 ID 空值规则明确，不清其他数据集 |
| 10 | P2 | debug 与归档 application ID 混淆：归档为产品族 ID，Context 为安装身份，不据此授予正式包信任 |
| 11 | P2 | 64 GiB age 标签再加头部超过 16 MiB 余量：额外输入预算改 17 MiB，仍验证长度和 EOF |
| 12 | P2 | 工具整体 Python 下限错取主包：按 rpds-py 固定依赖要求改为 Python ≥3.11，保留 typing-extensions 的 PSF-2.0 许可 |
| 13 | P2 | 合法登记能使 overview 永远超过 256 KiB：每页最多 16 项且按字节限量，补总数/绑定 revision 的游标，不截断路径 |
| 14 | P2 | 上层仍写第二登记权威/封闭白名单无 evidence：同步主规范，直接列原库证据；无法恢复仍进入只读救援 UI，不无限阻塞界面 |

收尾还明确计划仅进程内登记、秘密捕获返回统一 SecretCapability 信封，并澄清启动参数只产生只读预检候选，不能绕过 locations 直接启用另一可写根；格式/平台评审分别再次复核通过。

以上均已修订并经对应独立评审复核关闭。没有把发现问题后的自查当作独立复核。

## 实际验证与剩余门槛

- Draft 2020-12 Schema 结构检查、全部 45 个正向/10 个反向结构向量通过；按指定 `$defs` 和根角色分派分别校验，禁用网络引用。样例 hash/长度是明确标记的结构占位，不是实际归档。
- 使用隔离 Python 3.11 工具环境及 ADR 固定依赖；严格 JSON 解析另拒绝重复键、非有限数字。日期真实性、u64 边界、字节限制、跨文件唯一性/归属、ZIP/KDF 和 IO 仍需实现层验证，不能由 JSON Schema 覆盖。
- 实际运行 `python scripts/check-docs.py`、补充标题锚点核对、`python scripts/manage-version.py check`、`git diff --check`，均通过；源码仍为 0.2.15 / Android 30。运行 `python scripts/check-secrets.py --gitleaks <Gitleaks 8.30.1>`，可达历史/工作树/提交元信息均为 0 findings；没有运行版本 set 或演练发行 CI。
- 未验证：age 新依赖三端编译/最低 API、原子替换与持久性故障注入、SAF 提供者行为、原库证据/投影转换、第三方 age 互操作、实际 RSS/KDF 耗时及完整三端矩阵。TODO 调查使用的是既有基线隔离构建，不能替代这些检查。
