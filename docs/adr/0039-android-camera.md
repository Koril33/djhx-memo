# ADR-0039：Android 应用内拍照

为支持[插图面板](../../spec/client/image-input.md)中的实时取景、闪光灯及前后镜头切换，采用 Google 维护的 [AndroidX CameraX 1.4.2](https://developer.android.com/jetpack/androidx/releases/camera#1.4.2)。系统相机 Intent 无法在面板中嵌入取景画面，直接使用 Camera2 则需要自行适配设备旋转、相机会话和预览变换。

锁定 `androidx.camera` 的 `camera-core`、`camera-camera2`、`camera-lifecycle` 和 `camera-view` 为 1.4.2，沿用现有 AndroidX 与 Kotlin 工具链。许可证为 Apache-2.0，传递依赖按 [Gradle 锁](../../android/app/gradle.lockfile)和[随包通知](../../android/THIRD_PARTY_NOTICES.txt)核对。升级时复核预览、旋转、设备兼容性和授权行为。

Camera View 间接引入同版 Camera Video 和 Google 维护的 [Auto Value](https://github.com/google/auto) 注解 1.6.3（Apache-2.0）。仅绑定预览与[静态拍摄](https://developer.android.com/media/camera/camerax/take-photo)，相机硬件可选，不申请录音或媒体库权限。相册复用 AndroidX Activity 的[系统照片选择器](https://developer.android.com/training/data-storage/shared/photopicker)。桌面沿用现有 WebView 用户文件输入和原生分块通道，[关闭 Tauri 内置拖放处理](https://v2.tauri.app/reference/config/#dragdropenabled)以便编辑器获取落点和文件。

CameraX 1.4.2 会先通过 `JpegBytes2Disk` 写入中间文件并更新 EXIF，输出到流时也会经过这一步。指定应用私有缓存中的单次拍摄文件，可将中间文件与目标文件放在同一个独立目录，写入回调结束后统一清理。保留 CameraX 的方向处理与 core 的元数据清洗。
