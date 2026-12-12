# 统一发行版本

> 客户端身份和存储的重设计归入 [0.3.0 发行范围](client-0.3.0.md)。v1 前的安装、数据与格式边界遵循[客户端存储规范](client-storage.md)，版本递增、历史制品和发行授权仍按本规范执行。

## 范围与来源

CLI 工程的 Cargo 清单及锁文件从阶段 1 开始纳入版本检查；独立发行制品采用 mxm-{version}-windows-x64.zip 与 mxm-{version}-linux-x64.tar.gz，随 Release 提供独立签名目录 mxm-current.json。Windows、Linux、Android、Web、CLI、core 和 Go 服务端属于同一个发行单元，共用 [config/release.json](../config/release.json) 中的稳定 SemVer `version`。Android 使用同文件的正整数 `android_version_code`，新发行严格递增。官网、开发工具和第三方依赖不在统一编号范围内。

各构建清单、锁文件中的项目自身版本、两份 OpenAPI `info.version` 和服务端开发版本文件是该来源的受管理副本，只能通过 `scripts/manage-version.py set` 同步。OpenAPI `info.version` 表示文档所属发行，不是协议或 API 路径版本；`openapi` 格式版本不随发行递增。文档不另设全仓版本号。

协议号、API 路径、本机数据库 schema、服务端数据库 schema 独立演进。schema 以各自迁移序列为准，不为对齐发行版本增加迁移。更新目录信封、格式版本和防回放序号也不随产品版本重置。

## 递增与构建

- 在准备一次新发行时确定版本，多次提交和构建可以共用该发行目标。`set VERSION --android-code CODE` 必须同时增加两值；相同输入重复执行只同步副本，不再次递增。禁止回退或仅替换同一版本的制品。
- 普通 Go 构建显示 `<version>-dev`；正式打包从唯一来源读取版本，通过 `-ldflags -X main.version=… -X main.commit=…` 覆盖开发默认值。提交号标识构建来源，不作为另一套发行版本。Android debug 后缀及显式隔离测试覆盖值保留。
- `check` 只读核对全部受管理副本；`check --base REF` 另比较基线：版本不变时 code 必须不变，版本增加时 code 必须增加，二者均不得回退。首次引入来源时，基线从桌面清单及 Android 正式默认值读取。
- tag 必须是 `v<version>`。正式发行另以 `--previous-tag` 指定最近一次既有产品发行标签，确认版本和 code 都严格增加；CI 用 `previous-tag` 从祖先标签中选择该基线，不能用无关工具标签替代。
- 同一 tag 的源码构建全部发行组件。Web 静态包也必须构建、检查、归档，随草稿 Release 提供；不自动部署或公开。版本相同不代表各设备同时安装或服务器已经部署。

## 文档与检查

AGENTS 和索引只链接版本来源与发行记录，不手写滚动版本元组。模块说明不维护“当前源码版本”；历史规范、测试基线、发行记录保留当时数值和上下文，不全仓替换旧版本。公开状态、部署状态和验收状态只在对应发行记录中陈述，不由源码版本推断。

日常 CI 调用只读版本检查和文档链接检查；发行 CI 先检查版本、基线及 tag，再构建和核对实际制品。具体命令见 [发行流程](../docs/client-release.md)。检查通过不替代设备验收；workflow 修改须由维护者审阅后再用于发版。

Windows 制品分别校验 PE 字符串版本与固定版本字段：字符串允许发行 SemVer 或其补零四段形式，固定字段必须为发行号三段加末尾零；不能以显示形式不同判定软件版本不同。

首次采用本规则不改写既有 tag、制品、数据库及签名身份；统一编号从下一次新发行开始。
