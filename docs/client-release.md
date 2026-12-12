# 统一产品发行

> 0.3.0 正在进行[候选验证](releases/0.3.0-validation.md)。新 ID 和目录的安装及数据保全按[存储专项](../spec/client-storage.md)执行，同版编辑器验收见[开发与验收计划](client-0.3.0-development.md)。实际发行仍按下述版本、签名与授权流程。

版本行为只在[统一发行版本](../spec/release-versioning.md)定义，唯一来源是 [config/release.json](../config/release.json)。Windows、Linux、Android、Web、core、服务端共同发行。日常操作见[生产发行入口](production-release.md)：维护者审阅合并后执行publish，以正式tag授权本次公开与部署。

## 准备与检查

在仓库根目录使用 Python 3.11 或更新版本，仅依赖标准库。以下 VERSION/CODE 是占位参数，应替换成维护者确定的目标。

```text
python scripts/manage-version.py set VERSION --android-code CODE
python scripts/manage-version.py check
python scripts/manage-version.py check --base main
python scripts/manage-version.py previous-tag
python scripts/manage-version.py check --tag vVERSION --previous-tag vPREVIOUS
```

`set` 同时维护唯一来源及以下副本，准备全部编辑后再写入；相同输入可重复同步。若中途磁盘写入失败，可能留下部分文件，须先恢复或重新同步，不得带不一致状态发版。`check` 不写文件、不构建、不获取依赖。`--base` 用于开发基线比较，`--previous-tag` 用于严格检查新发行；`previous-tag` 在当前提交祖先中选最高稳定产品标签，排除指向当前提交的同号标签。所有历史产品标签应保持原位，不移动或覆盖。

| 受管理副本 | 范围 |
|---|---|
| desktop/package.json、web/package.json 及各自 package-lock.json | 项目自身版本和锁文件根包版本 |
| core/Cargo.toml、desktop/src-tauri/Cargo.toml 及各自 Cargo.lock | 两个内部 crate 的版本；不修改第三方依赖 |
| desktop/src-tauri/tauri.conf.json | 桌面应用版本 |
| android/app/build.gradle.kts | 正式默认 versionName/versionCode；保留 debug 和隔离测试覆盖 |
| server/cmd/memo-server/version_generated.go | 普通 Go 构建的 `<version>-dev` 默认值 |
| spec/openapi.yaml、spec/web-openapi.yaml | info.version；不修改 openapi 格式版本 |

开发程序的 `-dev` 后缀不是独立版本：它来自同一来源，提示该二进制没有走正式打包入口。`scripts/package-server.sh` 先检查副本，再读取唯一版本，通过 Go ldflags 覆盖二进制变量并写入 BUILD.txt；不依赖手写 `memo_version`。提交号仍单独记录。

## CI 与发行产物

- `version-check.yml`：PR/main 的轻量只读检查，比较基线、检查副本及文档链接；不需要签名密钥。手动运行时指定用于比较的 base_ref。
- `release.yml`：先检查所有版本、前一标签和当前tag，构建原生包、服务端、Web并核对包内版本。汇总job等待测试和全部平台成功后建立内部draft，再显式调用production-release。普通workflow_dispatch只构建；不能据tag或构建号宣称已公开。
- Web job运行本地检查，再用 `release-artifacts.py package-web` 写入构建输出的release.json并打包静态资源和许可证。正式tag的生产流水线部署该包到/app/；包内元数据不作为新的公网资源开放。
- `release-artifacts.py verify` 在对应平台 job 核对 APK 身份和版本及有效签名、DEB 版本、Windows 安装器 file/product version、服务端 BUILD.txt 与二进制输出；Web 打包时核对归档内容和元数据。它不替代安装升级验收、原证书连续性复核或运行行为测试。
- `production-release.yml` 使用同一审核提交的tag，按服务器预留序号签名、冻结附件、部署Go/Web、公开Release并最后推广current；`catalog.yml`改为只读检查，避免重复签名。失败恢复使用release.py resume，不覆盖旧附件。

workflow 修改须经维护者审阅后再打 tag。测试、签名包验收、草稿转公开、镜像推广和生产部署各自记录实际结果；同号不代表所有环境已升级。

## 本轮交付边界

版本治理的首次交付与测试事实保留在[治理验证记录](release-versioning-validation.md)。自动生产发行的契约见[spec](../spec/automated-release-deployment.md)，操作见[生产发行](production-release.md)；实施与首次真实发行分别验收。本轮自动化实施不代替维护者首次正式publish。

## 历史发行记录

以下是原有按版本追加的流程和事实，保留当时编号与上下文；与统一发行操作不同的旧编号方式不再用于新发行。

> 0.2.2实施补充：个人源文件、两源核验、Linux别名与安全推广顺序见[下载镜像运行手册](download-mirror-deployment.md)及[验证记录](releases/0.2.2-validation.md)。以下历史部署/回滚说明不授权将已推广的签名current回退低序号；0.2.2使用独立持久feed与文件区。当前未执行生产部署。

0.1.10统一发布Windows EXE、Linux DEB、原证书Android APK（code11），以及Windows更新签名和SHA256SUMS。实际分发、官网签名目录及升级结果以[0.1.10记录](releases/0.1.10-validation.md)为准；图形与名称的固定变更入口见[品牌流程](brand-change-workflow.md)。Windows/Linux跳过0.1.9，Android保留0.1.9系统安装器兼容入口。

下文旧版章节保留历史，不代表当前Android仍缺原证书。官网下载数据由[静态清单](../website/downloads.json)统一生成，同批部署完整构建并执行浏览器JS检查。保持旧标签/附件，不覆盖已公开版本。

Gitea 保存开发分支和评审记录。审核通过后，以保留历史的方式合并到 `main`，将同一主分支和发布标签推到 [GitHub 仓库](https://github.com/Koril33/djhx-memo)。发布者从同一发布提交分别构建各平台，GitHub Release 保存安装包、变更说明和 SHA-256 校验值。

草稿安装包的三端验收执行方式和记录模板见 [发布前虚拟机验收实施手册](release-vm-validation.md)。

0.1.5 的 Windows/Android 更新器与[本地发行工具](update-publishing.md)已实现，Windows 正式目录已部署；Android 已补齐原证书正式 APK，debug/unsigned 保留资料用途，AppImage 仍待实现。本文既有 0.1.3 Release 记录不改变；SHA256SUMS 不能替代更新签名，推送源码不等于发布安装包。

## 0.1.7 安装屏障补丁

[0.1.7](https://github.com/Koril33/djhx-memo/releases/tag/v0.1.7)修复登录账号后SSE长连接阻止安装屏障排空，三端继续使用原安装身份、更新信任根和Android证书（code8）。0.1.5/0.1.6旧进程需先切本机空间并等待旧流结束再安装，或正式安装包覆盖原目录。Linux仍手动DEB。实际源码/附件哈希、目录推广、测试及升级边界见[发布验证](releases/0.1.7-validation.md)。旧标签/资产保持不变。

## 0.1.6 客户端

本版加入多选trash/撤销/单Markdown导入及Android左滑，沿用0.1.5更新信任根、原APK证书和协议/schema。发行附件为`djhx-memo-0.1.6-windows-x64-setup.exe`、`.exe.sig`、`djhx-memo-0.1.6-linux-amd64.deb`、`djhx-memo-0.1.6-android.apk`及SHA256SUMS。实际构建输入、哈希、分发和三端升级进度见[发布验证](releases/0.1.6-validation.md)；不能把候选附件或目录推广单独当完整升级已通过。

## 0.1.5 客户端与 Android 附件

本次 Windows/Android 更新器保持协议 2、local schema 3；core/server 版本仍为 0.1.4，无需仅为客户端版本重新部署账号服务。完整本轮结果见[0.1.5 发布检查](releases/0.1.5-validation.md)，独立评审见[core](reviews/client-0.1.5-core-review.md)和[平台](reviews/client-0.1.5-platform-review.md)。

| 平台 | 附件与本次边界 |
|---|---|
| Windows x64 | `djhx-memo-0.1.5-windows-x64-setup.exe` 和 `.exe.sig`；Tauri 更新签名不等于 Authenticode |
| Linux amd64 | `djhx-memo-0.1.5-linux-amd64.deb`；继续系统包管理，无 Linux 自动安装能力 |
| Android 正式 | `djhx-memo-0.1.5-android.apk`；原证书、versionCode6，包含两种 ABI |
| Android debug | `djhx-memo-0.1.5-android-debug.apk`；独立测试身份，不覆盖正式安装 |
| Android unsigned | `djhx-memo-0.1.5-android-release-unsigned.apk`；需原证书签名，不可直接安装 |

本轮维护者先授权公开 debug/unsigned 作为临时构建资料，后已追加原证书正式 Android APK；操作与更新目录推广规则见[签名发布说明](update-publishing.md#7-本次-android-待签名附件例外)。Windows/Linux 资产与旧标签不替换，Android 正式下载与序号2签名目录现已使用0.1.5。

## 0.1.4 安装包与升级顺序

本次客户端、core 和服务端版本为 0.1.4，同步协议为 2。先完成[交叉评审](reviews/client-0.1.4-review.md)和[三端实际验证](releases/0.1.4-validation.md)，备份并升级服务端，再公开 Release；旧客户端会收到升级提示，不能继续与协议 2 服务端同步。HTTP 路径仍为 `/v1`，不表示完整产品 v1 已验收。

| 平台 | 构建入口 | GitHub 附件名 |
| --- | --- | --- |
| Windows x64 | `desktop/`：`npm run tauri build -- --bundles nsis -- --locked` | `djhx-memo-0.1.4-windows-x64-setup.exe` |
| Linux amd64 | `desktop/`：`npm run tauri build -- --config src-tauri/tauri.linux.conf.json --bundles deb -- --locked` | `djhx-memo-0.1.4-linux-amd64.deb` |
| Android | 按 Android README 重建双 ABI JNI/绑定，使用原证书签名 release APK | `djhx-memo-0.1.4-android.apk` |
| 服务端 Linux amd64 | `bash scripts/package-server.sh` | `djhx-memo-server-0.1.4-linux-amd64.tar.gz` |

Android 核验 `app.djhx.memo`、`versionCode=5`、两种 ABI 和原发布证书；Windows 当前包未做代码签名。附统一 `SHA256SUMS`，从公开附件重新下载逐一核对后才更新官网版本及下载链接。旧包、旧 tag 和既有 Git 历史保留。

2026-11-12 已发布 [v0.1.4](https://github.com/Koril33/djhx-memo/releases/tag/v0.1.4)，四个包、统一清单的公开下载及官网链接均已核验；云端已配套升级到协议 2，实际证据见上述发布记录。

服务端升级保留原 epoch，并保全旧二进制、数据库/WAL/SHM 和一致快照。新 schema 不能由旧程序直接打开；公网重新接收写入后，不能自动恢复旧备份而丢弃新写入。部署实际结果与公开附件以发布记录和 Release 状态为准。

## 0.1.3 安装包

发布标签为 `v0.1.3`。Windows 优先，Linux 和 Android 可从同一标签构建后追加。0.1.3 是客户端版本，v1 验收状态见[产品规范](../spec/product-v1.md)。

| 平台 | 构建入口 | GitHub 附件名 |
| --- | --- | --- |
| Windows x64 | 在 `desktop/` 执行 `npm ci` 后运行 `npm run tauri build -- --bundles nsis -- --locked` | `djhx-memo-0.1.3-windows-x64-setup.exe` |
| Linux amd64 | 在 Linux 主机的 `desktop/` 执行 `npm ci` 后运行 `npm run tauri build -- --config src-tauri/tauri.linux.conf.json --bundles deb -- --locked` | `djhx-memo-0.1.3-linux-amd64.deb` |
| Android | 按 [Android 构建与签名](../android/README.md#构建)生成并核验签名 release APK | `djhx-memo-0.1.3-android.apk` |

Windows 核验安装、启动和版本，Linux 核验 DEB 架构、安装和启动，Android 核验 `app.djhx.memo`、`versionCode=4`、两种 ABI 与原发布证书。随 Release 提供 `SHA256SUMS`，每行由小写 SHA-256、两个空格和附件名组成。追加平台时一并更新校验文件与版本说明，再从公开链接核对下载。

2026-11-09已补齐三个平台附件和统一校验清单，Windows保留原上传文件；实际来源、哈希及公开下载验证见[发布记录](website-deployment.md#github-release-附件)，本机构建验证见[Android](releases/0.1.3-android-validation.md)和[Linux](releases/0.1.3-linux-validation.md)。GitHub CLI/API登录与Git SSH推送是两种凭据能力，上传附件需要相应仓库的Contents写权限；令牌保存在系统keyring或仓库外私有配置，不写入命令示例、日志和源码。

## mxm 独立归档

首发的签名包、目录和首装脚本与桌面、Android、服务端和 Web 一起进入冻结的草稿制品。草稿上传或部署中断时，执行既有 `release.py resume` 流程，由脚本核对原 run 和附件后续传。相同版本的签名目录、安装脚本和校验和均复用首次冻结字节。缺少冻结材料或发现摘要冲突时保留草稿，按[生产发行操作](production-release.md)检查。恢复时如遇 `FROZEN_CLI_CATALOG_EXPIRED`，说明这套草稿的 CLI 更新目录已过有效期，需以新版本重新准备发行。

release 工作流在 Windows x64 和 Ubuntu 24.04 x64 分别构建启动器与 CLI，并生成与统一版本匹配的 ZIP 和 tar.gz。正式 tag 路径用既有制品签名身份签署两个归档，用独立目录签名身份生成 `mxm-current.json`。签署目录后，由 core 离线核对两个目标、摘要和制品签名，再把归档、签名和目录加入同一次 Release。手动构建只产生 CI 制品。

CLI stable 读取公开 Release 的独立目录。签发脚本沿用 30 天有效期，过期返回 `UPDATE_EXPIRED`。维护者需在到期前安排有效的新目录与公开制品；本次工作不授予签名、部署或发布权限。GUI/Android 的目录、目标标识和已有回放状态沿用各自的契约。[CLI 验收](cli-development-plan.md)
