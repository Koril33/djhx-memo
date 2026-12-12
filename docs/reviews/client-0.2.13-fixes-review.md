# 0.2.13 三项修复独立静态复核

日期：2026-12-03。基线 `v0.2.13`，最终实现 `e2b6884`，规范见 [修复契约](../history/release-scopes/client-fixes-0.2.13.md)。主实现代理与独立 `contract_review` 子代理分别检查；子代理只读复核，未独立执行测试。原生/联调/运维执行证据由主代理记录在[实施验证](../research/client-0.2.13-fix-validation.md)，不把这次静态复核称为第三方设备验收。

## 实现复核与收口

- migration008仅追加hidden_at，旧迁移校验未改；隐藏不抹除身份、所属账号或旧凭据吊销状态。删除事务复核操作者确切token和目标状态，登录原子清revoked_at/hidden_at。原DELETE吊销和新record删除分离。
- Web路由白名单包含合法UUID/record，Cookie/CSRF/Origin及会话绑定边界保留。最初缺少成功删除正向Web测试，已补实际204、重复204及列表过滤，既有拒绝用例仍保留。
- 桌面最初仅在读取后校验最新目标不足以覆盖EditorSession内部异步flush，已在open的flush后安装前增加guard。全局run、生命周期、切号和关闭入口取消旧导航。保留逻辑documentKey，不以DOM复用替代迟到回执保护。
- 最初组合状态检查位于缓存activate之后，会提前改变缓存当前身份，已把组合守卫移到activate之前。
- 有界EditorState按正文和generation恢复；最终CodeMirror滚动快照方向经静态确认，实际700→700由主代理Windows原生复测确认。子代理没有执行该窗口测试。
- 各端删除局部状态和空间/会话代次保护静态复核未发现新阻断项。完整竞态/语言/主题设备矩阵仍见实施验证中未测部分。

最终server/core/规范静态差异未发现新的阻断项；这不是绝对无漏洞声明，也不是客户端公开Release批准。

## 部署与回退复核

schema8不能直接回旧二进制。兼容fallback不只认识migration008，还必须保留登录清hidden_at，否则回退期间重登可能产生“有效却隐藏”的设备。已据此制作兼容构建，并由主代理执行隐藏→fallback重登→候选可见的实际往返测试。

初版部署脚本的两个阻断问题及收口：

1. root离线迁移失败后可能留下服务账号不能写的WAL/SHM/runtime侧车：抽出restore_owner，限定DB本体/WAL/SHM/epoch/epoch.lock，拒绝符号链接，在成功和回退启动前执行。
2. 回退任一步异常会跳过备份timer恢复：改为嵌套finally，保留异常链，确保暂停后尝试恢复timer。

同时拒绝systemd参数中的$、换行/回车，正确转义引号及百分号；备份目录由前置root私有mkdtemp创建，限定父路径和私有所有权；Web目标另做冲突及链接检查；失败不恢复旧库覆盖新写入；fallback启动后核验实际binary hash、health、epoch和原argv。再次静态复核后，这些阻断项均已收口。

执行结果为主代理生产更新成功，配对备份timer和health正常；独立复核代理没有运行部署，也没有在生产制造回退故障。
