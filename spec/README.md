# 行为规范

- [实例管理中心与站长授权](instance-admin.md)

按需要回答的问题进入。实现进度、实测环境和部署结果见[工程文档](../docs/README.md)。

## 用户如何操作笔记

- [0.3.11 编辑、图片与分享](client/experience-0.3.11.md) · [第三轮试用](client/preview-3-0.3.11.md) · [长文编辑](client/long-document-0.3.11.md) · [Android 系统收发与单篇副本](client/note-transfer.md)（试用阶段）

- [平台与离线笔记](product-v1.md) · [桌面窗口与文档切换](client/desktop-session.md) · [设置和设备状态](client/native-settings.md)
- [Markdown 编辑与预览](client/editor.md) · [搜索](client/search.md) · [列表、导入与导出](client/list-actions.md) · [回收站与彻底删除](permanent-deletion.md)
- [图片引用与导出](attachments.md) · [图片插入、预览与容量](client/image-input.md) · [0.3.8 看图与翻图](client/image-input.md#笔记图片查看器) · [公开只读分享](share.md)
- [浏览器账号客户端](web-client.md) · [mxm 命令行客户端](cli-client.md) · [mxm 0.3.8 行为修订](cli-stability.md)

## 数据怎样保存与同步

- [空间、目录、备份与恢复](client-storage.md) · [文件和归档格式](client-storage-s0.md) · [存储操作接口](client-storage-api.md)
- [数据模型](data-model.md) · [账号与设备授权](auth.md) · [增量同步与冲突](sync-protocol.md) · [首次初始化](sync-bootstrap.md)
- [图片传输与持久化](attachment-lifecycle.md) · [离线回收](attachment-auto-gc.md)

## 模块怎样对接

- [UI 与 core 的职责](core-api.md) · [原生桥接](core-bridge.md) · [错误与恢复](error-codes.md)
- [HTTP 与 SSE](api.md) · [图片 HTTP 接口](attachment-api.md) · [原生 OpenAPI](openapi.yaml) · [浏览器 OpenAPI](web-openapi.yaml)
- [跨实现一致性场景](conformance/README.md) · [存储 Schema](schemas/client-storage-v1.schema.json)

## 软件怎样交付

- [统一版本](release-versioning.md) · [正式发行与部署](automated-release-deployment.md)
- [客户端更新](automatic-updates.md) · [Linux DEB 更新](linux-deb-updates.md)（[跨发行版实现与验收](../docs/client-0.3.6-development.md)） · [Android 安装诊断](android-install-compatibility.md) · [官网下载入口](website-home.md)
