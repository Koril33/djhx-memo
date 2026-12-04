# web 协作规范

遵循 [全局规范](../AGENTS.md)。

版本统一遵循[发行规范](../spec/release-versioning.md)，以[唯一来源](../config/release.json)为准；本模块不独立递增发行版本。

独立 Web 专项遵循 [Web 首版契约](../spec/web-client.md) 与 [ADR-0026](../docs/adr/0026-web-client.md)，首版聚焦同源账号空间。预览、编辑器和样式应复用稳定组件。同步、冲突与权限规则由服务端裁决。新增产品范围先修改 `spec/` 及相应 ADR；跨端抽取组件需要覆盖现有桌面调用。
