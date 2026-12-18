# 架构决策记录

- [ADR-0001：v1 范围与可靠性基线](0001-v1-baseline.md)
- [ADR-0002：M0 原生绑定验证依赖](0002-native-probe.md)
- [ADR-0003：此前 Windows 开发环境与本机配置边界](0003-local-toolchain-validation.md)
- [ADR-0004：Linux 开发工具链的安装与隔离](0004-linux-development-toolchains.md)
- [ADR-0005：核心实现依赖与可重复构建](0005-core-and-build-dependencies.md)
- [ADR-0006：Go 服务端依赖](0006-server-dependencies.md)
- [ADR-0007：桌面依赖](0007-desktop-dependencies.md)
- [ADR-0008：Android 依赖](0008-android-dependencies.md)
- [ADR-0009：云端公钥加密备份与本机拉取工具](0009-backup-tools.md)
- [ADR-0010：统一品牌母版与开发期图标生成工具](0010-brand-assets.md)
- [ADR-0011：客户端统一使用离线 Lucide 图标子集](0011-offline-interface-icons.md)
- [ADR-0012：MIT 授权与开源前本地审计](0012-open-source-license-and-audit.md)
- [ADR-0013：离线代码着色](0013-offline-code-highlighting.md)
- [ADR-0014：静态官网构建](0014-static-website.md)

- [ADR-0015：单条彻底删除与同步协议 2](0015-permanent-deletion.md)
- [ADR-0016：三端自动更新与静态签名发行目录](0016-automatic-updates.md)（后续 DEB 方案见 ADR-0033）
- [ADR-0017：GitHub Actions CI/CD（构建、测试自动化与发布草案）](0017-github-actions-ci.md)
- [ADR-0018：CodeMirror 笔记内查找](0018-codemirror-search.md)
- [ADR-0019：更新目录签名与官网部署的自动化边界](0019-update-catalog-website-ci.md)
- [ADR-0020：jade-ivory母版与可重复渲染资源包](0020-jade-ivory-brand-render.md)
- [ADR 0021：桌面Markdown格式检查，0.2.2候选依赖/待兼容验证](0021-desktop-markdownlint.md)
- [ADR 0022：个人服务器主下载源，0.2.2传输/部署设计待实施评审](0022-primary-download-source.md)
- [ADR-0023：首次云同步采用一致快照与增量追赶（0.2.9 已实现）](0023-sync-snapshot-bootstrap.md)
- [ADR-0024：Markdown 图片作为独立内容寻址对象（0.2.10 草案）](0024-markdown-image-attachments.md)
- [ADR-0025：账号笔记以实时只读链接分享（提议）](0025-public-note-sharing.md)
- [ADR-0026：首版 Web 采用同源账号在线架构](0026-web-client.md)
- [ADR-0027：统一产品发行版本](0027-unified-release-versioning.md)
- [ADR-0028：统一编排发行与受限自动部署（提议）](0028-automated-release-deployment.md)

- [ADR-0030：v1 前重建原生客户端身份与分层存储（0.3.0 设计，待实施）](0030-client-storage.md)

新增依赖前记录确切版本、理由、许可证与维护来源；工具探针的通过不能代替业务验收。
- [ADR-0031：S0 存储格式校验与备份依赖](0031-storage-contract-dependencies.md)
- [ADR-0032：mxm 参数解析与平台适配](0032-cli-shell.md)
- [ADR-0033：Linux 应用内使用 APT 安装已验证的 DEB](0033-linux-deb-in-app-updates.md)（0.3.2 候选采用）
- [ADR-0034：mxm 独立包、补全及自更新](0034-cli-standalone-updates.md)
- [ADR-0035：mxm 的设备凭据与一次性同步](0035-cli-account-credentials.md)
- [ADR-0036：原生更新协调与桌面重开](0036-update-coordination.md)
- [ADR-0037：Linux DEB 取包与安装分别判断](0037-deb-update-capabilities.md)（0.3.6 已实施）
- [ADR-0038：实例管理与数据服务的边界](0038-instance-admin.md)
- [ADR-0039：Android 应用内拍照](0039-android-camera.md)
- [ADR-0040 设备侧收发笔记与生成阅读副本](0040-note-transfer.md)（0.3.11 提案，未实施）
