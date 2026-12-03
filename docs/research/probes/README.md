# 隔离实验复核材料

这些文件仅用于复核调研中的原型实验，**不是正式实现补丁，也不应直接应用到产品分支**。完整边界见[设备删除方案](../revoked-device-removal-0.2.13.md)和[笔记切换方案](../note-switch-flash-0.2.13.md)。不包含真实凭据、正文或数据库。

## 设备事务实验

文件：[Go 测试源码](forget-device-experiment.go.txt)。依赖 v0.2.13 服务端既有 `setup/testEnv` 测试辅助函数，只在一次性源码副本中复核：

1. 从 `v0.2.13` 准备隔离源码副本，复制该文件到 `server/forget_research_test.go`。
2. **仅在副本**将 `server/auth.go::login` 的设备 UPSERT 从 `revoked_at=NULL` 扩展为 `revoked_at=NULL,hidden_at=NULL`。测试函数会在其临时数据库添加新列，不要修改正式迁移或用户数据库。
3. Linux 上在 server 目录运行 `go test -run '^TestResearchForgetActorAndLoginRace$' -count=1 -v .`。该副本没有正式迁移，新 SQL 对其他未建新列的测试库不可用，所以不能用它跑完整套件后宣称产品实现完成。
4. 本轮 Windows 交叉编译：`GOOS=linux GOARCH=amd64 CGO_ENABLED=0 go test -c -o <临时二进制> .`，再在 Ubuntu VM 中执行 `-test.run '^TestResearchForgetActorAndLoginRace$' -test.v`，使用临时 TMPDIR。

预期为单测通过，覆盖操作者再校验、活跃设备拒绝、跨账号拒绝、重复隐藏、原子重登恢复可见、旧 token 拒绝及十轮隐藏/重登并发。隐藏操作为私有事务函数，**没有测试新的 HTTP 删除路由或四端 UI**。

## 笔记切换实验

- [隔离原型差异](note-switch-experiment.patch)：仅 App.svelte / Editor.svelte，基于 v0.2.13。
- [DOM 对照探针](flash-dom-probe.mjs.txt)、[状态/滚动/撤销探针](flash-state-probe.mjs.txt)、[CDP 辅助](cdp-helper.mjs.txt)。

复核需独立 Tauri 应用标识、独立测试数据目录和 Windows VM；不得连接个人正在使用的应用。将文本探针复制到临时目录并恢复 `.mjs` 后缀，CDP 辅助命名为 `cdp.mjs`，使导入路径匹配。回环调试地址为 `127.0.0.1:39326`，必须在启动隔离应用前设置；远程 VM 通过受控回环转发访问。不要把调试端口绑定到公网。该说明不要求复用本机私有 SSH 配置。

原型差异为零上下文格式，只可在一次性、干净的 `050752d` 副本中用 `git apply --unidiff-zero <差异文件绝对路径>` 应用，使用锁文件构建；不要将它套到不同版本。DOM 探针只允许在选中的本机空间运行，创建合成笔记并检查节点/disabled；状态探针创建 FLASH_A/B，输入标记、切换、滚动和撤销，输出 JSON。探针及截图路径在临时目录，不在正式仓库运行。

本轮结果见[摘要](../client-0.2.13-fix-results.json)。原型缺少正式缓存上限、最新导航意图和完整逻辑代次保护，审核时应明确拒绝直接合并。实际实施必须按方案补全，再跑对应 NS 验收场景。
