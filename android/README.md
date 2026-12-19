# Android 客户端

本分支采用 `site.djhx.memo`。调试包使用 `site.djhx.memo.debug`，与正式包及旧版分别安装。应用通过 Android Context API 解析 `filesDir/data`、`filesDir/config`、`noBackupFilesDir/state` 和 `cacheDir`。安装前先保全旧包中的笔记和附件。目录、空间登记、SAF 输出及备份恢复的关口见[存储实施计划](../docs/client-storage-implementation.md)。

## 编辑与同步

点击编辑页顶栏的空间名称可查看保存、同步和重试状态。可写源码页底部常驻撤销和重做，左右滑动其余工具可插入标题、列表、链接、引用、代码、简单表格等 Markdown 标记。撤销历史与系统文本菜单共用。首行只做视觉强调，正文、光标、首行图片和导出内容保持原义。

从其他应用分享文字或最多九张 JPEG、PNG 图片时，先核对预览和目标，再选择新建、插入当前光标或追加到其他笔记。应用不会自动保存收到的内容。笔记「分享」分别提供发送副本与账号公开链接，导出文件不会创建公开链接。已创建的公开链接可长按选取局部文字，或点网址旁的复制图标复制完整链接。过长的网址可以横向滚动。刷新位于分享状态右侧，重新生成和停止分享均需确认。详见[系统收发和单篇副本](../spec/client/note-transfer.md)。

在编辑页点顶栏的图片按钮，可在相册或文件中一次选择最多 9 张 JPEG、PNG 图片，也可拍摄并确认一张照片。批量插入保留系统返回顺序，一次撤销整批。选图取消、数量超限或其中任一张处理失败时，笔记正文保持原样。详见[图片输入](../spec/client/image-input.md)。

账号笔记列表滚动到顶部后可下拉同步。已有同步正在进行时等待该次结果。手动同步也可从「保存与同步状态」进入。本机和只读空间不显示下拉刷新。笔记列表「更多」提供导入、导出、回收站和设置，编辑页「更多」只列出笔记相关操作。

## 设置

设置在主窗口内采用[分组总览](../spec/client/native-settings.md#android-分组总览与系统栏)。外观、语言、时区直接在总览选择。点「空间与账号」切换空间、查看同步和图片用量、管理分享或登录。登录设备有独立入口。笔记列表点空间名、点更新提示仍可直达，返回原入口。

- **备份与恢复**提供创建、定期备份、验证和恢复。创建选项只适用于本次备份。恢复会先核验文件，再确认新建独立数据集。
- **导入与导出**使用系统文件选择器导入和导出偏好 JSON、导出空间或回收站 ZIP。账号空间还可从本机或恢复空间复制笔记。
- **本机存储**提供存储概览、检查本机存储和切换数据集。可核对登记问题和待核验数据库。笔记和附件随各空间保存在应用私有目录。

## 应用内更新

取消安装后，若提示需要恢复更新状态，可在「软件更新」中重试。恢复核心服务期间，笔记编辑和图片输入暂时停用。若仅剩安装记录或临时授权需要清理，仍可继续编辑。

打开「软件更新」先查看版本、检查结果与当前可执行的操作。在「下载源」一行选择官网、GitHub 或自定义 HTTPS 镜像。展开「验证与缓存详情」可查看签名目录、可用的包地址、验证状态和缓存位置。未下载和待核验分别提示，安装仍以原生校验结果为准。

正式 APK 进入可用前台后等待 3～10 秒检查版本，持续使用时每 4 小时重新检查。进程退到后台时停止下载，下次回前台重新判断。默认只在系统报告为非计费的网络上自动下载。设置 → 软件更新可切换为只提醒、手动检查，或允许计费与计费状态未知的网络下载。导入偏好可能同时改变这些设置。手动检查不会自动取包。

完整包通过核验后可从主界面或设置点击“保存并安装更新”。系统要求授权时，授权完成后回到应用核对版本，再次点击安装。默认使用 PackageInstaller，设置中保留“通过系统安装器安装”。安装交给系统确认，不保证自动重开。结果仍未知时先关闭系统安装页，再取消等待继续编辑。调试包、隔离验证包不向正式更新目录自动取包。行为及验证边界见[更新规范](../spec/automatic-updates.md)和[安装与恢复](../spec/android-install-compatibility.md)。

源码发行版本以[统一来源](../config/release.json)为准，规则见[统一发行版本](../spec/release-versioning.md)；公开、部署与验收事实见[发行记录](../docs/releases/)。下文旧版章节仅记录历史。

**0.1.10/code11已公开发布**，统一品牌、单篇Markdown导出和删除留白；API35正式0.1.9→0.1.10安装/原笔记保留通过，边界见[0.1.10记录](../docs/releases/0.1.10-validation.md)。

0.1.9/code10历史安装兼容补丁：PR #21已合并，增加显式系统安装器兼容入口、固定失败分类与按尝试恢复。来源见[安装兼容规范](../spec/android-install-compatibility.md)，修复检查见[验证记录](../docs/android-install-compatibility-validation.md)，正式分发与API35的0.1.8→0.1.9升级见[0.1.9发布记录](../docs/releases/0.1.9-validation.md)。Civi的浏览器覆盖成功属于0.1.8手动恢复，不等于新兼容入口已通过真机检查。

0.1.8（code9）历史三端版已公开发布原证书双ABI APK，整理红底删除/回收站、导入导出、账号入口和状态/更新页面。API35模拟器已完成原证书0.1.7→0.1.8线上安装与原ID合成笔记保留，实际测试及未完成矩阵见[本轮验证](../docs/releases/0.1.8-validation.md)。core仍0.1.7，签名与应用身份保持；0.1.5历史debug/unsigned仅保留资料用途。

0.1.4 已公开发布，其三端验证、原发布签名和协议 2 部署记录见[发布验证](../docs/releases/0.1.4-validation.md)。

Kotlin + Jetpack Compose 原生客户端，通过 UniFFI 调用共享 Rust core。最低系统设为 Android 10（API 29），APK 同时包含 arm64-v8a 与 x86_64。Kotlin 源码命名空间沿用 `app.djhx.memo`，安装与权限以应用 ID 为准。应用数据与加密凭据保存在 Android 私有空间，卸载或清除数据前请先导出。

## 构建

先按 [开发环境](../docs/dev-setup.md) 准备 Rust、JDK 21、Android SDK Platform 36、Build Tools 36.1.0、Platform Tools 与 NDK 30.0.16248370。实测 Rust 为 1.99.1。Linux 脚本使用 cargo-ndk 4.1.2，Windows 脚本使用 NDK 自带的 Clang。项目自带 Gradle Wrapper 8.13（附 SHA256）、AGP 8.13.0、Kotlin 2.0.21 和依赖锁文件。SDK、JDK 路径和可选代理按主机配置。

在仓库根目录执行 Linux/Bash 命令；以下 JDK/SDK 路径应按实际安装位置调整：

```bash
export JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64
export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.16248370"
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
./android/scripts/build.sh
```

该入口先编译真实 core，生成 Kotlin 绑定并打包两种 ABI，然后运行 JVM 测试、detekt（包含 Kotlin 格式）、Android Lint 和 debug/release APK 构建。直接运行 Gradle 前也必须先运行 `android/scripts/build-native.sh`，生成文件不入仓库。依赖锁文件与 Wrapper SHA256 随源码提交。`uniffi.toml` 使用 Android cleaner 配置：API 34+ 用系统 cleaner，低版本回退 JNA，不能把生成绑定当作普通 JVM 默认配置。APK assets 随包包含 core 与 Android 运行时依赖的许可证通知；更新依赖后运行 `python3 android/scripts/generate-notices.py` 重新生成 Android 通知。

Linux 原生入口 `build-native.sh` 使用宿主 `.so` 生成 UniFFI 绑定，并输出 `arm64-v8a` 和 `x86_64` 的 Android 动态库。两种主机的构建入口都从同一份 core 源码和 `uniffi.toml` 生成 `app/build/generated/uniffi` 与 `app/src/main/jniLibs`。依赖版本、工具链和签名密钥共同决定 APK 的内容。

Windows 原生 PowerShell 入口如下。准备 MSVC、两种 Rust Android 目标和 SDK CMake，路径可通过 `-AndroidSdk`、`-JavaHome` 或本机 `.local/dev-env.json` 选择。开发 IDE 使用兼容 AGP 8.13 的 Android Studio。配置步骤见 [Windows 开发说明](../docs/dev-setup-windows.md)。

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
& .\android\scripts\build.ps1
```

PowerShell 入口读取 Windows 宿主 DLL 的 UniFFI 元数据，交叉编译两种 Android ABI，然后执行 JVM 测试、detekt、Lint 和 debug APK 构建。使用 `-NativeOnly` 可为 Android Studio 预先生成绑定和 JNI。用 `-GradleTasks @('assembleDebug','assembleRelease')` 可选择打包任务。需要本机代理时用 `-UseProxy` 或 `-ProxyUrl`。

- debug APK：`android/app/build/outputs/apk/debug/app-debug.apk`，使用 Android 调试签名，可对本机测试服务器使用 HTTP。
- release APK：`android/app/build/outputs/apk/release/`，仅支持 HTTPS；签名环境变量缺失时生成 unsigned APK。
- 正式可安装 APK 需要本机持有发布密钥，设置 `DJHX_ANDROID_KEYSTORE`、`DJHX_ANDROID_STORE_PASSWORD`、`DJHX_ANDROID_KEY_ALIAS`（默认 `djhx-memo`）和 `DJHX_ANDROID_KEY_PASSWORD`。不得提交密钥或密码，也不得将它们写进命令日志。持续升级必须使用同一签名密钥。

公开源码不包含发布密钥，开发者可直接构建独立 debug 包，或用自己的密钥签署 release；自行签名的包不能覆盖原发行者签名的已安装 release。`app-release-unsigned.apk` 也不能直接当作已签名安装包。不要为测试删除原应用数据或替换其签名身份。

格式整理使用 `cd android && ./gradlew detekt -Pformat`；随后再运行无 `-Pformat` 的 detekt 确认结果。

## 测试

```bash
cd android
./gradlew testDebugUnitTest detekt lintDebug
./gradlew connectedDebugAndroidTest
```

Windows 的 Gradle 命令相应改为 `.\gradlew.bat`。`connectedDebugAndroidTest` 会管理并卸载测试应用；如需保留现有 debug 数据，先构建 `assembleDebug assembleDebugAndroidTest`，使用 `adb install -r` 安装两个 APK，再运行 `adb shell am instrument -w -r site.djhx.memo.debug.test/androidx.test.runner.AndroidJUnitRunner`。这一路径需检查逐项 instrumentation 状态与汇总，不能只看 adb 进程退出码。release 测试始终覆盖安装，不卸载或清数据。

仪器测试除独立验证桥接 UI 协调的故障注入案例外，实际调用 JNI 和 SQLite，验证中文/emoji、重开持久性、搜索、任务源码勾选、回收站、ZIP、Keystore、持续输入保存、旋转与组合输入 span。服务端联调测试默认跳过；通过环境变量 `DJHX_ANDROID_TEST_SERVER_URL` 和 `DJHX_ANDROID_TEST_INVITE_CODE` 注入隔离测试实例地址及单次邀请码才运行（Gradle 将其传为 `serverUrl` / `inviteCode` instrumentation 参数）。不得将变量内容提交到仓库或打印到日志。邀请码只用于临时 fixture，不使用真实账号。模拟器访问开发机使用 `http://10.0.2.2:<port>`，此功能仅在 debug 构建允许。

使用单次邀请码时，分别指定 `ServerIntegrationTest#invitationLoginExplicitImportTwoDeviceSyncAndRevocation` 和 `PermanentDeletionTest#accountPermanentDeletionConvergesThroughRealHTTP`，每次生成新的邀请码。两个用例均等待账号引导完成后再写入。

断网、多账号和重开测试使用独立空白模拟器。让模拟器内的隔离 Go 服务监听 `127.0.0.1`，也可用 `adb reverse` 映射开发机上的隔离服务。在被测 debug 应用的私有 `files/offline-integration-fixture.json` 写入整型端口 `port` 及两个独立单次邀请码 `first`、`second`，仅运行 `app.djhx.memo.ServerIntegrationTest#offlineWriteSurvivesReopenAndCannotLeakToAnotherAccount`。测试读取后删除该文件，仅切断测试进程连接隔离服务的回环链路。未提供文件时该用例跳过。

0.1.2 的滚动复现、设备检查与安装包见 [客户端修正验证](../docs/client-fixes-0.1.2-validation.md)；0.1.1 的实际结果见 [Android 界面预览验证](../docs/android-ui-preview-validation.md)；0.1.0 的既有检查保留在 [Android 验证记录](../docs/android-validation.md)。

0.1.3 的双ABI重编、围栏代码高亮、原签名覆盖升级与设备回归见[发布验证](../docs/releases/0.1.3-android-validation.md)，公开附件见[客户端发布](../docs/client-release.md)。

## 交互与边界

未登录即可新建笔记；空白草稿不创建数据库记录。正常输入 300ms 防抖、连续输入最多约 1 秒请求提交，失焦、切换及后台立即请求提交。仅成功事务返回后显示已保存；保存失败保留缓冲，可重试、复制或另存新笔记。源码编辑使用平台 ScrollView 承载同一 EditText，拖动、惯性和边界由系统处理，保留点击定位与长按选区；语法着色不重设文本或移除输入法组合 span。

列表提供品牌与当前空间、搜索、一行摘要和底部新建按钮。编辑页保留返回、空间与保存状态、插图、预览和更多操作。点击状态可分别查看本机保存、云同步、最近同步时间及手动同步。重要错误与保存救援继续直接显示。源码与预览切换保留同一个 EditText、正文和原生撤销；预览及只读空间中的原生编辑器隐藏、禁用并退出无障碍树。

账号与设置包含邀请注册、登录、已保存空间切换、注销、本机笔记显式复制导入、恢复空间复制与设备吊销。本机内容默认暂不导入。预览只原生渲染 CommonMark AST，HTML 展示为文本，只加载 core 授权的笔记附件，链接仅允许 http/https 并交系统浏览器。ZIP 由 core 生成，通过系统文件选择器创建新文档，失败不显示成功。

轻触预览中的图片可查看大图，长按可打开操作菜单。横竖屏下的查看器工具栏均避开系统栏和屏幕挖孔。查看器按正文位置逐张加载，支持双点局部放大、双指缩放和适应窗口时横滑切图。图片另存为先打开系统文件选择器，返回后复核原附件并保存原始字节。复制时只向剪贴板交付当前图片的临时只读 URI，关闭大图后仍可粘贴。图片副本只保留在内存，最长十分钟，切换空间、退出账号、检测到剪贴板替换或进程结束后失效。详见[图片交互规范](../spec/client/image-input.md)。

可写源码页的顶栏图片按钮打开底部面板。相机授权后显示实时取景，点按展开拍摄，按设备能力提供切换镜头、闪光灯和重拍。确认后才插入，照片不发布到系统相册。相册使用系统照片选择器，另保留文件入口，两者都不依赖相机或整库读取权限。实现取舍见 [ADR-0039](../docs/adr/0039-android-camera.md)。

应用忙或更新暂时锁定编辑时，确认页会保留照片并提示等待。恢复后请点「使用照片」完成插入。拍摄会短暂使用应用私有缓存，读取完成后清理，进程中断的残留在下次启动时清理。确认页在内存中持有预览和待插入的照片，取消、重拍或插入失败后须重新拍摄。

隔离包的 `ImageInputTest` 用合成 JPEG 检查取消、正文变化、旋转后确认、去重提交和选区替换。设备验收另需验证首次拒绝权限后选图、再次授权、实时预览和关闭释放、切换镜头、闪光灯、重拍及确认后预览。

应用名与界面品牌统一为 **DJHX Memo**；debug 启动器名称为 **DJHX Memo Debug**。包名、签名、私有数据路径和 Keystore 身份保持不变，可用同一发布签名覆盖升级。图标母版和衍生步骤见[品牌设计](../docs/brand-guidelines.md)，不能单独手改某个 Android 尺寸。

设置按显示、空间、设备、数据分组；显示页提供语言（跟随系统／简体中文／English）、外观（跟随系统／浅色／深色）和显示时区（上海／UTC／跟随系统）。默认语言与外观跟随系统，中文系统使用简体中文，其余语言回退英文；默认时区为 `Asia/Shanghai`。显示偏好写入 `filesDir/config/preferences.json`，重启有效。语言与明暗切换通过 Compose 重组更新现有原生编辑器，保留正文、选区和输入法组合 span；系统配置导致 Activity 重建时，ViewModel 保留编辑缓冲。日期均按独立选择的 locale 与 ZoneId 格式化，协议、存储、排序和导出仍保持原来的 UTC 语义。

操作图标由 [统一图标源](../assets/ui-icons/UPSTREAM.json) 生成，按 24dp 图形、48dp 触控区域显示，提供本地化可访问名称和长按提示。不要手改 `ic_ui_*.xml`；许可证随包位于 `assets/licenses/lucide.txt`。应用 Logo 与操作图标分别维护，配色与布局约定见 [界面设计](../docs/ui-design.md)。

首次登录／注册默认服务器为 `https://memo.djhx.site`。用户填写的其他地址作为本设备表单草稿保留，现有账号优先使用其已保存服务器地址。此偏好不保存密码、邀请码或 token。

英文资源位于 `app/src/main/res/values/strings.xml`，简体中文位于 `values-zh-rCN/strings.xml`。界面、可访问名称及错误消息使用资源 ID；错误按 core 稳定错误码映射固定提示，不显示服务端原始消息。新增可见文案须同时补齐两种资源及相同位置参数，并通过 `PresentationTest` 资源一致性检查；正文、账号名和设备名称不翻译。

UI、网络恢复触发及 WorkManager 共享应用单例 core；后台仅尽力执行，不承诺固定时间同步。UI 不实现同步、outbox、冲突裁决或数据迁移。安全凭据使用每个账号独立的 Keystore AES-GCM key，加密失败由 core 保持进程内凭据并提示用户。

独立评审及修复依据见 [Android 评审](../docs/reviews/android-review.md)。创建已提交但回包未知时，平台保留原创建请求内容，获取原 Note 后继续提交全部续写；只有返回正文与可见缓冲一致才显示保存成功。跨空间切换前先完成本地提交并清空旧空间的界面列表。

## 隔离验证包

在 Windows 会话中先按上述步骤生成 JNI，再执行 `gradlew.bat assembleDebug assembleDebugAndroidTest -PisolatedValidation`。该可选属性将 debug 应用标识设为 `site.djhx.memo.validation014`，测试包为 `site.djhx.memo.validation014.test`，使用独立的 Android 私有空间。

从根目录可用 `DJHX_ANDROID_TEST_SERIAL` 指定 Android Emulator 的 adb serial，再执行开发说明中的 Go 显式文件集测试。`TestPermanentDeletionAndroidHTTP` 启动隔离 Go HTTP 实例，通过模拟器的 `10.0.2.2` 映射运行永久删除 JNI 联调；不会使用生产邀请码或账号。此自动入口仅支持 Android Emulator，物理设备需另配网络。

## 0.1.6 列表与文件操作

普通列表长按条目进入多选，顶栏提供取消、数量、三态全选和删除；全选仅作用于当前搜索结果。非多选时左滑超过半行并松手移入回收站，底部提示可撤销；普通删除不再逐次确认，彻底删除仍独立确认。更多菜单提供“导入Markdown”，使用系统选择器选一个UTF-8 `.md` 文件，正文限1MiB；文件名不写入正文，标题仍从首个非空行派生。账号导入先提示会同步，本机空间可未登录导入。

发行机可用 `-PreleaseValidation` 选择 release instrumentation 目标，测试包应以同一发布证书签名，只用于明确隔离的模拟器正式包升级验证，不在真实设备卸载/清数据。签名变量仍按上文设置；此属性不改变正式应用ID、版本或运行行为。

原证书升级仪器测试可额外传 `-PupdateFixtureApk=<已验签APK绝对路径>`，将候选仅复制到`build/`下的androidTest assets（不进入应用release）；instrumentation 参数用`updateApk=asset:update-candidate.apk`。测试先复制到目标应用私有cache，再按实际更新器一样解析/提交PackageInstaller，避免shell创建的外部文件在Android存储沙箱中被拒绝。普通构建不包含此fixture。

`PublishedUpgradeTest` 仅在专用模拟器正式包0.1.5上显式设置`publishedUpgrade=1`时运行：从真正签名官网目录检查/下载，使用原生AppUpdates安装流程并确认系统更新。可选`localProxyPort`只设置测试进程的HTTPS代理（模拟器主机别名），不是设备或其他主机的公共配置。系统替换APK会终止旧instrumentation进程，必须由宿主核对versionCode7，再运行`upgradedInstallationRetainsTheCommittedNote`确认最后缓冲；不能把旧进程断开单独当成功。

## 0.1.10品牌与单笔记导出

当时源码为0.1.10/code11，显示名和sunrise资源由[统一品牌配置](../assets/brand/profile.json)生成；不要手工改applicationId来刷新图标。编辑页更多菜单导出点击时的Markdown快照，列表和设置保留空间ZIP。使用系统SAF创建单个`.md`，Activity重建/切换笔记不会重定向当前请求，写入关闭后才报告成功；进程丢失快照需重新发起，不把正文放进Bundle。契约见[0.1.10](../spec/client-0.1.10.md)。

`NoteExportTest`验证真实ContentResolver写入、失败与请求隔离，文档fixture只在测试APK中声明。`NoteExportPickerTest`需显式参数`-e nativeNoteExport 1`，在专用测试设备打开真实系统文件选择器并重建Activity/切换笔记；宿主还需读取其合成输出，核对测试回执的文件名和SHA256。默认不自动向设备共享目录写入文件。

## 0.2.2 下载源设置

软件更新固定提供memo.djhx.site/GitHub，来源由core持久保存、跨账号共用。下载中切源会先取消并等待原生完成回执，不自动重新下载；等待期间仍可返回/编辑，准备安装时禁用。目录验签/撤回仍使用memo固定feed。Android不增加markdownlint/对照滚动。`UpdateSourceTest`通过真实JNI验证切源与Activity重建后的来源保留；隔离模拟器结果及系统覆盖升级边界见[本轮记录](../docs/releases/0.2.2-validation.md)。

## 隔离预览和收缩验证

完成原生库、UniFFI 和许可准备后，在本目录用 `./gradlew -PpreviewApk :app:assembleRelease` 生成带独立应用标识的本机测试签名预览包。它可与正式版并存，不读取正式版数据，不能作为正式安装更新或替代发行验收。保留本机调试签名才能在预览包之间直接覆盖。

默认 release 使用 R8 和资源收缩，保留 UniFFI、JNA 反射入口与持久任务类名。预览构建额外加 `-PpreviewKeepResources` 可仅测试代码收缩，加 `-PpreviewUnoptimized` 可生成未收缩的对照包。每次输出到相同目录，先另存再切换参数。两项对照开关仅作用于预览构建。

## 笔记内查找和替换

在源码视图打开查找，展开替换行。键盘可用 `Ctrl+F` 查找和 `Ctrl+H` 替换。支持区分大小写、整词、正则和数字捕获组（如 `$1`）。默认按字面匹配，替换内容留空可删除命中。全部替换只处理当前笔记，一次撤销恢复。见[查找契约](../spec/client/search.md)。
