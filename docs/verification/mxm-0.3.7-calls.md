# mxm 0.3.7 脱敏调用记录

2026-12-15 · [返回双平台实测与问题清单](mxm-0.3.7.md) · `v0.3.7`（`ccabeefcd3cab42877f165e73518ceaf81c62993`）

本附录摘录实测结果。为保护测试数据，省略了实际账号、标识、路径、输入及部分参数。命令摘要仅用于查证。两个表独立编号，不能合计为通过率。退出码 1 或 2 可能是预期拒绝。搜索命中、回显、错误文案、数据去向和恢复完整性需结合主报告判断。

## 基础检查

同一序号在 Windows 和 Linux 各调用一次。两列分别记录退出码和可用的错误码。UTF-8 BOM、控制台探针和其他专项联调另见主报告。

| 序号 | 命令摘要 | 条件 | Windows | Linux |
| ---: | --- | --- | --- | --- |
| 1 | `--version` | — | 0 | 0 |
| 2 | `--help` | — | 0 | 0 |
| 3 | `help` | — | 0 | 0 |
| 4 | `help login` | — | 0 | 0 |
| 5 | `update --help` | — | 0 | 0 |
| 6 | `login --help` | — | 0 | 0 |
| 7 | `register --help` | — | 0 | 0 |
| 8 | `help backup restore` | — | 0 | 0 |
| 9 | `help image add` | — | 0 | 0 |
| 10 | `help share revoke` | — | 0 | 0 |
| 11 | `help sync` | — | 0 | 0 |
| 12 | `help devices` | — | 0 | 0 |
| 13 | `help copy` | — | 0 | 0 |
| 14 | `help conflict resolve` | — | 0 | 0 |
| 15 | `help storage activate` | — | 0 | 0 |
| 16 | `help space use` | — | 0 | 0 |
| 17 | `help task toggle` | — | 0 | 0 |
| 18 | `help search` | — | 0 | 0 |
| 19 | `help purge` | — | 0 | 0 |
| 20 | `help export` | — | 0 | 0 |
| 21 | `update --not-an-option` | 非法选项，错误中不显示摘要文件名 | 2 | 2 |
| 22 | `completions bash` | — | 0 | 0 |
| 23 | `completions fish` | — | 0 | 0 |
| 24 | `completions zsh` | — | 0 | 0 |
| 25 | `completions powershell` | — | 0 | 0 |
| 26 | `doctor` | 第一次检查，不建库 | 0 | 0 |
| 27 | `storage overview` | 只读查看空登记 | 0 | 0 |
| 28 | `status` | 首次创建独立本机空间 | 0 | 0 |
| 29 | `sync` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 30 | `logout` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 31 | `devices list` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 32 | `devices revoke` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 33 | `devices forget` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 34 | `conflict list` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 35 | `conflict show` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 36 | `conflict diff` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 37 | `conflict resolve --target --original-generation 1 --copy-generation 1` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 38 | `share list` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 39 | `share show` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 40 | `share create --expected-rev 1 --expected-version 1 --expires 1d --yes` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 41 | `share rotate --expected-rev 1 --expected-version 1 --expires 1d --yes` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 42 | `share revoke --expected-version 1 --yes` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 43 | `copy --from local` | — | 1 `ACCOUNT_SPACE_REQUIRED` | 1 `ACCOUNT_SPACE_REQUIRED` |
| 44 | `space use` | — | 1 `NOT_FOUND` | 1 `NOT_FOUND` |
| 45 | `--space list` | — | 1 `SPACE_UNAVAILABLE` | 1 `SPACE_UNAVAILABLE` |
| 46 | `show` | — | 1 `NOT_FOUND` | 1 `NOT_FOUND` |
| 47 | `task toggle --line 1` | — | 1 `NOT_FOUND` | 1 `NOT_FOUND` |
| 48 | `image list` | — | 1 `NOT_FOUND` | 1 `NOT_FOUND` |
| 49 | `delete` | — | 1 | 1 |
| 50 | `restore` | — | 1 | 1 |
| 51 | `purge --yes` | — | 1 | 1 |
| 52 | `login <测试名> --secrets-stdin` | 空输入，无解锁通道 | 1 `INVALID_SECRET_INPUT` | 1 `CREDENTIAL_LOCKED` |
| 53 | `register <测试名> --secrets-stdin` | 空输入，无解锁通道 | 1 `INVALID_SECRET_INPUT` | 1 `CREDENTIAL_LOCKED` |
| 54 | `new --sync` | — | 2 | 2 |
| 55 | `--space local new --sync` | — | 2 | 2 |
| 56 | `status --sync` | — | 2 | 2 |
| 57 | `sync --sync` | — | 2 | 2 |
| 58 | `login <测试名> --sync` | — | 2 | 2 |
| 59 | `--space local login <测试名>` | — | 2 | 2 |
| 60 | `task toggle --line 0` | — | 2 | 2 |
| 61 | `image add sample --start 0` | — | 2 | 2 |
| 62 | `--space local space use local` | — | 2 | 2 |
| 63 | `--space local storage overview` | — | 2 | 2 |
| 64 | `--space local backup create --output nope` | — | 2 | 2 |
| 65 | `--unlock-fd 2 list` | — | 2 | 2 |
| 66 | `show broken` | — | 2 | 2 |
| 67 | `purge` | — | 2 | 2 |
| 68 | `sync --generation 1` | — | 2 | 2 |
| 69 | `sync --note` | — | 2 | 2 |
| 70 | `sync --purge` | — | 2 | 2 |
| 71 | `sync --op-id` | — | 2 | 2 |
| 72 | `list` | 前面的参数错误不得创建笔记 | 0 | 0 |
| 73 | `image usage` | — | 0 | 0 |
| 74 | `new` | 空输入 | 1 `INVALID_REQUEST` | 1 `INVALID_REQUEST` |
| 75 | `new` | 空白和换行 | 1 `INVALID_REQUEST` | 1 `INVALID_REQUEST` |
| 76 | `new` | 非法 UTF-8 | 1 `INVALID_UTF8` | 1 `INVALID_UTF8` |
| 77 | `new` | 比 1 MiB 上限多 1 字节 | 1 `NOTE_TOO_LARGE` | 1 `NOTE_TOO_LARGE` |
| 78 | `new` | 恰好 1 MiB，含多字节字符 | 0 | 0 |
| 79 | `append` | 边界追加 1 字节 | 1 `NOTE_TOO_LARGE` | 1 `NOTE_TOO_LARGE` |
| 80 | `edit` | 非法 UTF-8 替换 | 1 `INVALID_UTF8` | 1 `INVALID_UTF8` |
| 81 | `show` | 原文与超限前一致 | 0 | 0 |
| 82 | `edit` | 2 MiB CRLF 规范化为 1 MiB | 0 | 0 |
| 83 | `show` | 一一核对 LF | 0 | 0 |
| 84 | `new --editor` | 外部编辑器新建 | 0 | 0 |
| 85 | `edit --editor` | 外部编辑器编辑 | 0 | 0 |
| 86 | `append --editor` | 外部编辑器追加 | 0 | 0 |
| 87 | `show` | 核对三次写入 | 0 | 0 |
| 88 | `append --expected-generation 1` | 拒绝旧代次 | 1 `LOCAL_GENERATION_CONFLICT` | 1 `LOCAL_GENERATION_CONFLICT` |
| 89 | `edit --editor` | 编辑器不存在 | 1 `EDITOR_START_FAILED` | 1 `EDITOR_START_FAILED` |
| 90 | `show` | 失败后原文未变 | 0 | 0 |
| 91 | `delete` | 普通删除 | 0 | 0 |
| 92 | `purge` | 管道传 yes 不构成交互确认 | 1 `CONFIRMATION_REQUIRED` | 1 `CONFIRMATION_REQUIRED` |
| 93 | `export --output --deleted-only` | 只含回收站 1 条 | 0 | 0 |
| 94 | `export --output --include-deleted` | 含回收站 2 条 | 0 | 0 |
| 95 | `export --output` | 普通 1 条 | 0 | 0 |
| 96 | `restore` | 恢复原 ID | 0 | 0 |
| 97 | `purge --yes` | 拒绝彻底删除活动条目 | 1 | 1 |
| 98 | `delete` | 再次普通删除 | 0 | 0 |
| 99 | `purge --yes` | 确认彻底删除 | 0 | 0 |
| 100 | `restore` | 禁止复活 | 1 | 1 |
| 101 | `edit` | 禁止复活 | 1 `NOTE_PURGED` | 1 `NOTE_PURGED` |
| 102 | `append` | 禁止复活 | 1 `NOTE_PURGED` | 1 `NOTE_PURGED` |
| 103 | `space use local` | — | 0 | 0 |
| 104 | `space current` | — | 0 | 0 |
| 105 | `space list` | — | 0 | 0 |
| 106 | `doctor` | — | 0 | 0 |

## 阶段调用

按记录顺序列出 400 次调用，包含故障复现、重试及清理。错误码仅取顶层 `error.code`，状态仅取字符串型 `state` 或 `sync`。隐藏输入按提示顺序记录是否关闭回显。表中“—”表示未采集或不适用，无法据此推断没有嵌套错误或没有交互。

### 第 1–100 次

| 序号 | 环境 | 命令族 | 退出码 | 错误码 | 状态 | 隐藏输入 |
| ---: | --- | --- | ---: | --- | --- | --- |
| 1 | Windows·A | `login` | 0 | — | — | — |
| 2 | Windows·A | `sync` | 0 | — | `synced` | — |
| 3 | Windows·A | `status` | 0 | — | — | — |
| 4 | Linux·A | `login` | 0 | — | — | 是、是 |
| 5 | Linux·A | `sync` | 0 | — | `synced` | — |
| 6 | Linux·A | `status` | 0 | — | — | — |
| 7 | Windows·A | `status` | 0 | — | — | — |
| 8 | Windows·A | `doctor` | 0 | — | — | — |
| 9 | Windows·A | `list` | 0 | — | — | — |
| 10 | Windows·A | `space list` | 0 | — | — | — |
| 11 | Windows·A | `devices list` | 0 | — | — | — |
| 12 | Linux·A | `status` | 0 | — | — | — |
| 13 | Linux·A | `status` | 0 | — | — | — |
| 14 | Linux·A | `doctor` | 0 | — | — | — |
| 15 | Linux·A | `list` | 0 | — | — | — |
| 16 | Linux·A | `space list` | 0 | — | — | — |
| 17 | Linux·A | `devices list` | 0 | — | — | — |
| 18 | Windows·多账号 | `login` | 0 | — | — | — |
| 19 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 20 | Windows·A | `new` | 0 | — | `synced` | — |
| 21 | Windows·A | `sync` | 0 | — | `synced` | — |
| 22 | Windows·A | `status` | 0 | — | — | — |
| 23 | Linux·A | `sync` | 0 | — | `synced` | 是 |
| 24 | Linux·A | `show` | 0 | — | — | — |
| 25 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 26 | Windows·多账号 | `status` | 0 | — | — | — |
| 27 | Windows·多账号 | `show` | 1 | `NOT_FOUND` | — | — |
| 28 | Windows·多账号 | `search` | 0 | — | — | — |
| 29 | Windows·多账号 | `devices list` | 0 | — | — | — |
| 30 | Linux·A | `task toggle` | 0 | — | `synced` | — |
| 31 | Linux·A | `append` | 0 | — | `pending` | — |
| 32 | Linux·A | `doctor` | 0 | — | — | — |
| 33 | Windows·A | `show` | 0 | — | — | — |
| 34 | Linux·A | `sync` | 0 | — | `synced` | — |
| 35 | Windows·A | `sync` | 0 | — | `synced` | — |
| 36 | Windows·A | `status` | 0 | — | — | — |
| 37 | Windows·A | `show` | 0 | — | — | — |
| 38 | Windows·A | `edit` | 0 | — | `synced` | — |
| 39 | Linux·A | `edit` | 1 | — | `conflict` | — |
| 40 | Linux·A | `conflict show` | 0 | — | — | — |
| 41 | Linux·A | `conflict list` | 0 | — | — | — |
| 42 | Linux·A | `conflict diff` | 0 | — | — | — |
| 43 | Linux·A | `conflict resolve` | 0 | — | `synced` | — |
| 44 | Windows·A | `sync` | 0 | — | `synced` | — |
| 45 | Windows·A | `status` | 0 | — | — | — |
| 46 | Windows·A | `show` | 0 | — | — | — |
| 47 | Windows·A | `show` | 0 | — | — | — |
| 48 | Windows·A | `search` | 0 | — | — | — |
| 49 | Windows·A | `share list` | 0 | — | — | — |
| 50 | Windows·A | `share show` | 0 | — | — | — |
| 51 | Windows·A | `image usage` | 0 | — | — | — |
| 52 | Windows·A | `search` | 0 | — | — | — |
| 53 | Windows·A | `search` | 0 | — | — | — |
| 54 | Windows·A | `search` | 0 | — | — | — |
| 55 | Windows·A | `search` | 0 | — | — | — |
| 56 | Windows·A | `search` | 0 | — | — | — |
| 57 | Windows·A | `search` | 0 | — | — | — |
| 58 | Windows·A | `search` | 0 | — | — | — |
| 59 | Windows·A | `search` | 0 | — | — | — |
| 60 | Windows·A | `search` | 0 | — | — | — |
| 61 | Windows·A | `search` | 0 | — | — | — |
| 62 | Windows·A | `image usage` | 0 | — | — | — |
| 63 | Windows·A | `status` | 0 | — | — | — |
| 64 | Windows·A | `new` | 0 | — | `local` | — |
| 65 | Windows·A | `space current` | 0 | — | — | — |
| 66 | Windows·A | `search` | 0 | — | — | — |
| 67 | Windows·A | `search` | 0 | — | — | — |
| 68 | Windows·A | `show` | 1 | `NOT_FOUND` | — | — |
| 69 | Windows·A | `space use` | 0 | — | — | — |
| 70 | Windows·A | `space current` | 0 | — | — | — |
| 71 | Windows·A | `copy` | 0 | — | — | — |
| 72 | Windows·A | `copy` | 0 | — | — | — |
| 73 | Windows·A | `space current` | 0 | — | — | — |
| 74 | Windows·A | `space use` | 0 | — | — | — |
| 75 | Windows·A | `space current` | 0 | — | — | — |
| 76 | Windows·A | `sync` | 0 | — | `synced` | — |
| 77 | Windows·A | `status` | 0 | — | — | — |
| 78 | Windows·A | `image usage` | 0 | — | — | — |
| 79 | Linux·A | `new` | 0 | — | `local` | — |
| 80 | Linux·A | `space current` | 0 | — | — | — |
| 81 | Linux·A | `search` | 0 | — | — | — |
| 82 | Linux·A | `search` | 0 | — | — | — |
| 83 | Linux·A | `show` | 1 | `NOT_FOUND` | — | — |
| 84 | Linux·A | `space use` | 0 | — | — | — |
| 85 | Linux·A | `space current` | 0 | — | — | — |
| 86 | Linux·A | `copy` | 0 | — | — | — |
| 87 | Linux·A | `copy` | 0 | — | — | — |
| 88 | Linux·A | `space current` | 0 | — | — | — |
| 89 | Linux·A | `space use` | 0 | — | — | — |
| 90 | Linux·A | `space current` | 0 | — | — | — |
| 91 | Linux·A | `sync` | 0 | — | `synced` | — |
| 92 | Linux·A | `status` | 0 | — | — | — |
| 93 | Linux·A | `image usage` | 0 | — | — | — |
| 94 | Linux·A | `status` | 0 | — | — | — |
| 95 | Linux·A | `sync` | 1 | `SECRET_SERVICE_UNAVAILABLE` | `credential_error` | — |
| 96 | Linux·A | `status` | 0 | — | — | — |
| 97 | Linux·A | `sync` | 1 | `CREDENTIAL_DECRYPT_FAILED` | `credential_error` | — |
| 98 | Linux·A | `sync` | 1 | `CREDENTIAL_LOCKED` | `credential_error` | — |
| 99 | Linux·A | `sync` | 0 | — | `synced` | — |
| 100 | Windows·A | `import` | 0 | — | `synced` | — |

### 第 101–200 次

| 序号 | 环境 | 命令族 | 退出码 | 错误码 | 状态 | 隐藏输入 |
| ---: | --- | --- | ---: | --- | --- | --- |
| 101 | Windows·A | `show` | 0 | — | — | — |
| 102 | Windows·A | `image add` | 0 | — | `synced` | — |
| 103 | Windows·A | `image list` | 0 | — | — | — |
| 104 | Linux·A | `sync` | 0 | — | `synced` | — |
| 105 | Linux·A | `image list` | 0 | — | — | — |
| 106 | Linux·A | `export` | 1 | `EXPORT_INCOMPLETE` | — | — |
| 107 | Linux·A | `sync` | 0 | — | `synced` | — |
| 108 | Linux·A | `export` | 0 | — | — | — |
| 109 | Windows·A | `share show` | 0 | — | — | — |
| 110 | Windows·A | `share create` | 1 | `SHARE_CONFIRMATION_REQUIRED` | — | — |
| 111 | Windows·A | `share rotate` | 1 | `SHARE_CONFIRMATION_REQUIRED` | — | — |
| 112 | Windows·A | `share revoke` | 1 | `SHARE_CONFIRMATION_REQUIRED` | — | — |
| 113 | Windows·A | `share show` | 0 | — | — | — |
| 114 | Windows·多账号 | `share show` | 1 | `NOT_FOUND` | — | — |
| 115 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 116 | Windows·多账号 | `search` | 0 | — | — | — |
| 117 | Windows·A | `image list` | 0 | — | — | — |
| 118 | Windows·A | `export` | 0 | — | — | — |
| 119 | Windows·A | `show` | 0 | — | — | — |
| 120 | Linux·A | `show` | 0 | — | — | — |
| 121 | Linux·A | `image usage` | 0 | — | — | — |
| 122 | Windows·独立目录 | `update` | 0 | — | — | — |
| 123 | Windows·独立目录 | `update` | 0 | — | — | — |
| 124 | Linux·独立目录 | `update` | 1 | `UPDATE_NETWORK` | — | — |
| 125 | Linux·独立目录 | `update` | 1 | `UPDATE_NETWORK` | — | — |
| 126 | Windows·独立目录 | `new` | 1 | `INVALID_REQUEST` | — | — |
| 127 | Windows·独立目录 | `new` | 0 | — | `local` | — |
| 128 | Windows·独立目录 | `show` | 0 | — | — | — |
| 129 | Windows·独立目录 | `new` | 1 | `INVALID_REQUEST` | — | — |
| 130 | Windows·独立目录 | `new` | 1 | `INVALID_REQUEST` | — | — |
| 131 | Windows·独立目录 | `new` | 1 | `INVALID_REQUEST` | — | — |
| 132 | Windows·独立目录 | `new` | 1 | `INVALID_REQUEST` | — | — |
| 133 | Windows·独立目录 | `new` | 0 | — | `local` | — |
| 134 | Windows·独立目录 | `show` | 0 | — | — | — |
| 135 | Windows·独立目录 | `new` | 1 | `INVALID_UTF8` | — | — |
| 136 | Windows·独立目录 | `new` | 1 | `NOTE_TOO_LARGE` | — | — |
| 137 | Windows·A | `sync` | 0 | — | `synced` | — |
| 138 | Windows·A | `append` | 1 | `NETWORK_UNAVAILABLE` | `offline` | — |
| 139 | Windows·A | `status` | 0 | — | — | — |
| 140 | Windows·A | `doctor` | 0 | — | — | — |
| 141 | Windows·A | `show` | 0 | — | — | — |
| 142 | Windows·A | `sync` | 0 | — | `synced` | — |
| 143 | Windows·A | `sync` | 0 | — | `synced` | — |
| 144 | Windows·A | `status` | 0 | — | — | — |
| 145 | Windows·A | `sync` | 1 | `RECEIPT_NOT_FOUND` | `unknown` | — |
| 146 | Linux·A | `sync` | 0 | — | `synced` | — |
| 147 | Linux·A | `append` | 1 | `NETWORK_UNAVAILABLE` | `offline` | — |
| 148 | Linux·A | `status` | 0 | — | — | — |
| 149 | Linux·A | `doctor` | 0 | — | — | — |
| 150 | Linux·A | `show` | 0 | — | — | — |
| 151 | Linux·A | `sync` | 0 | — | `synced` | — |
| 152 | Linux·A | `sync` | 0 | — | `synced` | — |
| 153 | Linux·A | `status` | 0 | — | — | — |
| 154 | Linux·A | `sync` | 1 | `RECEIPT_NOT_FOUND` | `unknown` | — |
| 155 | Windows·A | `sync` | 0 | — | `synced` | — |
| 156 | Windows·A | `show` | 0 | — | — | — |
| 157 | Windows·A | `show` | 0 | — | — | — |
| 158 | Windows·多账号 | `login` | 0 | — | — | — |
| 159 | Windows·多账号 | `sync` | 1 | `RATE_LIMITED` | `offline` | — |
| 160 | Windows·多账号 | `space list` | 0 | — | — | — |
| 161 | Windows·多账号 | `show` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 162 | Windows·多账号 | `show` | 1 | `NOT_FOUND` | — | — |
| 163 | Windows·多账号 | `search` | 0 | — | — | — |
| 164 | Windows·多账号 | `space current` | 0 | — | — | — |
| 165 | Windows·多账号 | `devices list` | 0 | — | — | — |
| 166 | Windows·多账号 | `devices list` | 0 | — | — | — |
| 167 | Windows·多账号 | `space use` | 0 | — | — | — |
| 168 | Windows·多账号 | `space current` | 0 | — | — | — |
| 169 | Windows·多账号 | `logout` | 1 | — | — | — |
| 170 | Windows·多账号 | `space current` | 0 | — | — | — |
| 171 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 172 | Windows·多账号 | `status` | 0 | — | — | — |
| 173 | Windows·多账号 | `show` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 174 | Windows·A | `devices list` | 0 | — | — | — |
| 175 | Windows·A | `devices revoke` | 0 | — | — | — |
| 176 | Windows·A | `devices list` | 0 | — | — | — |
| 177 | Windows·A | `devices forget` | 0 | — | — | — |
| 178 | Windows·A | `devices list` | 0 | — | — | — |
| 179 | Windows·独立升级目录 | `new` | 0 | — | `local` | — |
| 180 | Windows·独立升级目录 | `show` | 0 | — | — | — |
| 181 | Windows·多账号 | `login` | 0 | — | — | — |
| 182 | Windows·多账号 | `doctor` | 0 | — | — | — |
| 183 | Windows·多账号 | `list` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 184 | Windows·多账号 | `search` | 0 | — | — | — |
| 185 | Windows·多账号 | `search` | 0 | — | — | — |
| 186 | Windows·多账号 | `sync` | 1 | `RATE_LIMITED` | `offline` | — |
| 187 | Windows·隔离服务调试版 | `register` | 0 | — | — | — |
| 188 | Windows·隔离服务调试版 | `sync` | 0 | — | `synced` | — |
| 189 | Windows·隔离服务调试版 | `register` | 1 | `INVITE_INVALID` | — | — |
| 190 | Windows·隔离服务调试版 | `login` | 1 | `AUTH_INVALID_CREDENTIALS` | — | — |
| 191 | Windows·隔离服务调试版 | `login` | 0 | — | — | — |
| 192 | Windows·隔离服务调试版 | `sync` | 0 | — | `synced` | — |
| 193 | Windows·隔离服务调试版 | `new` | 0 | — | `synced` | — |
| 194 | Windows·隔离服务调试版 | `sync` | 0 | — | `synced` | — |
| 195 | Windows·隔离服务调试版 | `show` | 0 | — | — | — |
| 196 | Windows·隔离服务调试版 | `share show` | 0 | — | — | — |
| 197 | Windows·隔离服务调试版 | `share create` | 0 | — | — | — |
| 198 | Windows·隔离服务调试版 | `share list` | 0 | — | — | — |
| 199 | Windows·隔离服务调试版 | `share rotate` | 0 | — | — | — |
| 200 | Windows·隔离服务调试版 | `share rotate` | 1 | `SHARE_STATE_CHANGED` | — | — |

### 第 201–300 次

| 序号 | 环境 | 命令族 | 退出码 | 错误码 | 状态 | 隐藏输入 |
| ---: | --- | --- | ---: | --- | --- | --- |
| 201 | Windows·隔离服务调试版 | `share revoke` | 0 | — | — | — |
| 202 | Windows·隔离服务调试版 | `devices revoke` | 0 | — | — | — |
| 203 | Windows·隔离服务调试版 | `status` | 0 | — | — | — |
| 204 | Windows·隔离服务调试版 | `devices forget` | 0 | — | — | — |
| 205 | Windows·隔离服务调试版 | `logout` | 1 | — | — | — |
| 206 | Windows·隔离服务调试版 | `logout` | 0 | — | — | — |
| 207 | Windows·A | `backup create` | 1 | `STORAGE_INCOMPLETE` | — | — |
| 208 | Windows·A | `backup create` | 0 | — | — | — |
| 209 | Windows·恢复目录 | `backup verify` | 0 | — | — | — |
| 210 | Windows·恢复目录 | `backup restore` | 0 | — | — | — |
| 211 | Windows·恢复目录 | `backup restore` | 0 | — | — | — |
| 212 | Windows·A | `status` | 0 | — | — | — |
| 213 | Windows·恢复目录 | `space list` | 0 | — | — | — |
| 214 | Windows·恢复目录 | `show` | 0 | — | — | — |
| 215 | Windows·A | `show` | 0 | — | — | — |
| 216 | Windows·恢复目录 | `edit` | 1 | `RECOVERY_REQUIRED` | — | — |
| 217 | Windows·恢复目录 | `search` | 0 | — | — | — |
| 218 | Windows·恢复目录 | `list` | 0 | — | — | — |
| 219 | Windows·恢复目录 | `export` | 0 | — | — | — |
| 220 | Windows·A | `show` | 0 | — | — | — |
| 221 | Windows·恢复目录 | `sync` | 1 | `ACCOUNT_SPACE_REQUIRED` | — | — |
| 222 | Windows·恢复目录 | `space current` | 0 | — | — | — |
| 223 | Windows·A | `space current` | 0 | — | — | — |
| 224 | Windows·A | `export` | 1 | `EXPORT_INCOMPLETE` | — | — |
| 225 | Windows·A | `sync` | 0 | — | `synced` | — |
| 226 | Windows·A | `export` | 0 | — | — | — |
| 227 | Windows·A | `backup create` | 0 | — | — | — |
| 228 | Windows·A | `backup verify` | 0 | — | — | — |
| 229 | Linux·A | `export` | 1 | `EXPORT_INCOMPLETE` | — | — |
| 230 | Linux·A | `sync` | 0 | — | `synced` | — |
| 231 | Linux·A | `export` | 0 | — | — | — |
| 232 | Linux·A | `backup create` | 0 | — | — | — |
| 233 | Linux·A | `backup verify` | 0 | — | — | — |
| 234 | Linux·恢复目录 | `backup restore` | 0 | — | — | — |
| 235 | Linux·恢复目录 | `backup restore` | 0 | — | — | — |
| 236 | Linux·恢复目录 | `space list` | 0 | — | — | — |
| 237 | Linux·恢复目录 | `show` | 0 | — | — | — |
| 238 | Linux·A | `show` | 0 | — | — | — |
| 239 | Windows·独立目录 | `doctor` | 0 | — | — | — |
| 240 | Windows·独立目录 | `doctor` | 0 | — | — | — |
| 241 | Windows·A | `status` | 0 | — | — | — |
| 242 | Windows·A | `devices list` | 0 | — | — | — |
| 243 | Linux·A | `status` | 0 | — | — | — |
| 244 | Linux·A | `devices list` | 0 | — | — | — |
| 245 | Windows·隔离服务调试版 | `register` | 0 | — | — | — |
| 246 | Windows·隔离服务调试版 | `sync` | 0 | — | `synced` | — |
| 247 | Windows·隔离服务调试版 | `register` | 1 | `INVITE_INVALID` | — | — |
| 248 | Windows·隔离服务调试版 | `login` | 1 | `AUTH_INVALID_CREDENTIALS` | — | — |
| 249 | Windows·隔离服务调试版 | `login` | 0 | — | — | — |
| 250 | Windows·隔离服务调试版 | `sync` | 0 | — | `synced` | — |
| 251 | Windows·隔离服务调试版 | `logout` | 0 | — | — | — |
| 252 | Windows·隔离服务调试版 | `logout` | 0 | — | — | — |
| 253 | Windows·A | `status` | 0 | — | — | — |
| 254 | Linux·A | `status` | 0 | — | — | — |
| 255 | Windows·多账号 | `status` | 0 | — | — | — |
| 256 | Windows·A | `sync` | 0 | — | `synced` | — |
| 257 | Linux·A | `sync` | 0 | — | `synced` | — |
| 258 | Windows·A | `show` | 0 | — | — | — |
| 259 | Windows·A | `show` | 0 | — | — | — |
| 260 | Windows·A | `delete` | 1 | — | — | — |
| 261 | Linux·A | `sync` | 0 | — | `synced` | — |
| 262 | Linux·A | `list` | 0 | — | — | — |
| 263 | Linux·A | `list` | 0 | — | — | — |
| 264 | Linux·A | `search` | 0 | — | — | — |
| 265 | Linux·A | `search` | 0 | — | — | — |
| 266 | Linux·A | `purge` | 1 | `CONFIRMATION_REQUIRED` | — | — |
| 267 | Linux·A | `restore` | 0 | — | — | — |
| 268 | Windows·A | `sync` | 0 | — | `synced` | — |
| 269 | Windows·A | `show` | 0 | — | — | — |
| 270 | Windows·A | `purge` | 1 | — | — | — |
| 271 | Linux·A | `delete` | 0 | — | — | — |
| 272 | Linux·A | `purge` | 0 | — | — | — |
| 273 | Linux·A | `sync` | 0 | — | `synced` | — |
| 274 | Linux·A | `sync` | 0 | — | `synced` | — |
| 275 | Windows·A | `sync` | 0 | — | `synced` | — |
| 276 | Windows·A | `list` | 0 | — | — | — |
| 277 | Windows·A | `show` | 0 | — | — | — |
| 278 | Windows·A | `show` | 0 | — | — | — |
| 279 | Windows·A | `restore` | 1 | — | — | — |
| 280 | Windows·A | `show` | 0 | — | — | — |
| 281 | Windows·A | `show` | 0 | — | — | — |
| 282 | Windows·A | `sync` | 2 | — | — | — |
| 283 | Windows·A | `status` | 2 | — | — | — |
| 284 | Linux·A | `show` | 0 | — | — | — |
| 285 | Linux·A | `show` | 0 | — | — | — |
| 286 | Linux·A | `sync` | 2 | — | — | — |
| 287 | Linux·A | `status` | 2 | — | — | — |
| 288 | Windows·多账号 | `status` | 0 | — | — | — |
| 289 | Windows·多账号 | `new` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 290 | Windows·多账号 | `export` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 291 | Windows·多账号 | `doctor` | 0 | — | — | — |
| 292 | Windows·多账号 | `doctor` | 0 | — | — | — |
| 293 | Windows·多账号 | `list` | 1 | `BOOTSTRAP_NOT_READY` | — | — |
| 294 | Windows·多账号 | `search` | 0 | — | — | — |
| 295 | Windows·多账号 | `search` | 0 | — | — | — |
| 296 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 297 | Windows·多账号 | `show` | 0 | — | — | — |
| 298 | Windows·多账号 | `show` | 1 | `NOT_FOUND` | — | — |
| 299 | Windows·多账号 | `space use` | 0 | — | — | — |
| 300 | Windows·多账号 | `search` | 0 | — | — | — |

### 第 301–400 次

| 序号 | 环境 | 命令族 | 退出码 | 错误码 | 状态 | 隐藏输入 |
| ---: | --- | --- | ---: | --- | --- | --- |
| 301 | Windows·多账号 | `space current` | 0 | — | — | — |
| 302 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 303 | Windows·多账号 | `space current` | 0 | — | — | — |
| 304 | Windows·A | `devices list` | 0 | — | — | — |
| 305 | Windows·A | `devices forget` | 1 | `DEVICE_NOT_REVOKED` | — | — |
| 306 | Windows·A | `devices revoke` | 0 | — | — | — |
| 307 | Windows·多账号 | `sync` | 1 | `AUTH_REQUIRED` | `auth_required` | — |
| 308 | Windows·多账号 | `show` | 0 | — | — | — |
| 309 | Windows·多账号 | `status` | 0 | — | — | — |
| 310 | Windows·多账号 | `append` | 1 | `AUTH_REQUIRED` | `auth_required` | — |
| 311 | Windows·多账号 | `show` | 0 | — | — | — |
| 312 | Windows·A | `devices forget` | 0 | — | — | — |
| 313 | Windows·多账号 | `login` | 0 | — | — | — |
| 314 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 315 | Windows·A | `sync` | 0 | — | `synced` | — |
| 316 | Windows·A | `show` | 0 | — | — | — |
| 317 | Windows·A | `devices list` | 0 | — | — | — |
| 318 | Windows·多账号 | `logout` | 0 | — | — | — |
| 319 | Windows·多账号 | `space current` | 0 | — | — | — |
| 320 | Windows·多账号 | `show` | 0 | — | — | — |
| 321 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 322 | Windows·A | `devices forget` | 0 | — | — | — |
| 323 | Windows·多账号 | `space use` | 0 | — | — | — |
| 324 | Windows·A | `sync` | 0 | — | `synced` | — |
| 325 | Windows·A | `space current` | 0 | — | — | — |
| 326 | Windows·A | `search` | 0 | — | — | — |
| 327 | Windows·A | `doctor` | 0 | — | — | — |
| 328 | Linux·A | `sync` | 0 | — | `synced` | — |
| 329 | Linux·A | `space current` | 0 | — | — | — |
| 330 | Linux·A | `search` | 0 | — | — | — |
| 331 | Linux·A | `doctor` | 0 | — | — | — |
| 332 | Windows·多账号 | `sync` | 0 | — | `synced` | — |
| 333 | Windows·多账号 | `space current` | 0 | — | — | — |
| 334 | Windows·多账号 | `search` | 0 | — | — | — |
| 335 | Windows·多账号 | `doctor` | 0 | — | — | — |
| 336 | Windows·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 337 | Windows·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 338 | Windows·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 339 | Windows·独立目录 | `login` | 2 | — | — | — |
| 340 | Windows·独立目录 | `sync` | 2 | — | — | — |
| 341 | Windows·独立目录 | `status` | 2 | — | — | — |
| 342 | Linux·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 343 | Linux·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 344 | Linux·独立目录 | `login` | 1 | `INVALID_REQUEST` | — | — |
| 345 | Linux·独立目录 | `login` | 2 | — | — | — |
| 346 | Linux·独立目录 | `sync` | 2 | — | — | — |
| 347 | Linux·独立目录 | `status` | 2 | — | — | — |
| 348 | Windows·A | `status` | 0 | — | — | — |
| 349 | Windows·A | `show` | 0 | — | — | — |
| 350 | Windows·A | `edit` | 2 | — | — | — |
| 351 | Windows·A | `show` | 0 | — | — | — |
| 352 | Linux·A | `status` | 0 | — | — | — |
| 353 | Linux·A | `show` | 0 | — | — | — |
| 354 | Linux·A | `edit` | 2 | — | — | — |
| 355 | Linux·A | `show` | 0 | — | — | — |
| 356 | Windows·A | `sync` | 0 | — | `synced` | — |
| 357 | Windows·A | `show` | 0 | — | — | — |
| 358 | Windows·A | `show` | 0 | — | — | — |
| 359 | Windows·A | `show` | 0 | — | — | — |
| 360 | Windows·A | `delete` | 0 | — | — | — |
| 361 | Windows·A | `purge` | 0 | — | — | — |
| 362 | Windows·A | `sync` | 0 | — | `synced` | — |
| 363 | Windows·A | `list` | 0 | — | — | — |
| 364 | Windows·A | `list` | 0 | — | — | — |
| 365 | Windows·A | `search` | 0 | — | — | — |
| 366 | Windows·A | `share list` | 0 | — | — | — |
| 367 | Windows·A | `list` | 0 | — | — | — |
| 368 | Linux·A | `sync` | 0 | — | `synced` | — |
| 369 | Linux·A | `list` | 0 | — | — | — |
| 370 | Linux·A | `list` | 0 | — | — | — |
| 371 | Linux·A | `search` | 0 | — | — | — |
| 372 | Linux·A | `share list` | 0 | — | — | — |
| 373 | Linux·A | `list` | 0 | — | — | — |
| 374 | Windows·多账号 | `logout` | 0 | — | — | — |
| 375 | Windows·多账号 | `space current` | 0 | — | — | — |
| 376 | Linux·A | `devices list` | 0 | — | — | — |
| 377 | Linux·A | `devices revoke` | 0 | — | — | — |
| 378 | Linux·A | `status` | 0 | — | — | — |
| 379 | Linux·A | `new` | 0 | — | `pending` | — |
| 380 | Linux·A | `show` | 0 | — | — | — |
| 381 | Linux·A | `delete` | 0 | — | — | — |
| 382 | Linux·A | `purge` | 0 | — | — | — |
| 383 | Windows·A | `devices list` | 0 | — | — | — |
| 384 | Linux·A | `login` | 0 | — | — | 是、是 |
| 385 | Linux·A | `sync` | 0 | — | `synced` | — |
| 386 | Linux·A | `logout` | 0 | — | — | 是 |
| 387 | Linux·A | `space current` | 0 | — | — | — |
| 388 | Linux·A | `sync` | 1 | `ACCOUNT_SPACE_REQUIRED` | — | — |
| 389 | Windows·A | `devices list` | 0 | — | — | — |
| 390 | Windows·A | `devices forget` | 0 | — | — | — |
| 391 | Windows·A | `sync` | 0 | — | `synced` | — |
| 392 | Windows·A | `search` | 0 | — | — | — |
| 393 | Windows·A | `logout` | 0 | — | — | — |
| 394 | Windows·A | `space current` | 0 | — | — | — |
| 395 | Windows·多账号 | `status` | 0 | — | — | — |
| 396 | Windows·多账号 | `new` | 0 | — | `local` | — |
| 397 | Windows·A | `status` | 0 | — | — | — |
| 398 | Windows·A | `new` | 0 | — | `local` | — |
| 399 | Linux·A | `status` | 0 | — | — | — |
| 400 | Linux·A | `new` | 0 | — | `local` | — |
