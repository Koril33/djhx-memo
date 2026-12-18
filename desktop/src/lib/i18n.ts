// Local presentation only. Never translate note content or user-provided names.
export type Language = 'zh-CN' | 'en';
export const messages = {
  forgetDevice: { 'zh-CN': '删除记录', en: 'Remove record' },
  forgetDeviceConfirm: {
    'zh-CN': '删除这条已吊销设备记录？不会删除设备上的笔记；重新登录后会再次显示。',
    en: 'Remove this revoked device record? Notes on the device remain. Signing in again makes the record visible.',
  },
  forgetDeviceDone: { 'zh-CN': '设备记录已删除。', en: 'Device record removed.' },
  forgetDeviceFailed: {
    'zh-CN': '设备记录未能删除，请刷新后重试。',
    en: 'Could not remove the device record. Refresh and retry.',
  },
  deviceNotRevoked: {
    'zh-CN': '设备已重新登录或尚未吊销，请刷新后先吊销。',
    en: 'This device is active again or has not been revoked. Refresh and revoke it first.',
  },
  editorSettings: { 'zh-CN': '编辑器', en: 'Editor' },
  shareNote: { 'zh-CN': '分享笔记', en: 'Share note' },
  sharePublic: { 'zh-CN': '公开链接', en: 'Public link' },
  shareSnapshot: { 'zh-CN': '发送副本', en: 'Send a copy' },
  copyUnsaved: {
    'zh-CN': '副本包含打开此面板时尚未保存的编辑内容。',
    en: 'The copy includes unsaved edits from when you opened this panel.',
  },
  sharePaused: {
    'zh-CN': '本站已暂停公开访问。你仍可查看和停止已有分享。',
    en: 'Public access is paused. You can still review and stop existing shares.',
  },
  shareOldLink: {
    'zh-CN': '旧链接可能只显示文字。重新生成会更换链接，按本站当前设置分享已同步的图片。',
    en: 'Older links may show text only. A new link shares synced images according to this site’s current settings.',
  },
  shareCopyFailure: {
    'zh-CN': '无法访问剪贴板，请选中链接手动复制。',
    en: 'Clipboard unavailable. Select the link to copy it manually.',
  },
  shareUnconfirmed: {
    'zh-CN': '状态未确认，请刷新后重试。',
    en: 'State unconfirmed. Refresh and retry.',
  },
  refreshUsage: { 'zh-CN': '刷新用量', en: 'Refresh usage' },
  imageCapacity: { 'zh-CN': '图片空间', en: 'Image storage' },
  cloudImages: { 'zh-CN': '云端图片', en: 'Cloud images' },
  pendingImages: { 'zh-CN': '此设备待上传', en: 'Upload queue on this device' },
  shareLoading: { 'zh-CN': '正在读取分享状态', en: 'Loading share status' },
  neverSynced: { 'zh-CN': '尚未同步', en: 'Not yet synced' },
  stopShareConfirm: {
    'zh-CN': '停止后，旧链接无法再读取正文或图片。',
    en: 'The old link will no longer serve the note or its images.',
  },
  pasteSingleImage: {
    'zh-CN': '请一次粘贴一张静态图片。',
    en: 'Paste one static image at a time.',
  },
  dropImageCount: { 'zh-CN': '松开以插入 {count} 张图片', en: 'Drop to insert {count} images' },
  dropImages: { 'zh-CN': '松开以插入图片', en: 'Drop to insert images' },
  dropFormats: { 'zh-CN': '支持 JPEG、PNG', en: 'JPEG and PNG supported' },
  imageBatchLimit: { 'zh-CN': '每次最多插入 9 张图片。', en: 'Insert up to 9 images at a time.' },
  spaceUsed: { 'zh-CN': '已用 {used} / {limit}', en: '{used} used / {limit}' },
  localImageBytes: { 'zh-CN': '本机图片占用 {size}', en: 'Local images use {size}' },
  spacePolicy: { 'zh-CN': '查看空间说明', en: 'About image space' },
  spacePolicyText: {
    'zh-CN': '回收站笔记仍引用图片。删除笔记或清理设备缓存不会立即释放云空间；可带图片导出笔记。',
    en: 'Trashed notes still reference images. Deleting notes or clearing a device cache does not immediately free cloud space. Notes can be exported with images.',
  },
  quotaWarning: { 'zh-CN': '空间即将用尽', en: 'Nearly full' },
  quotaFull: { 'zh-CN': '空间已满', en: 'Full' },
  spaceRemaining: { 'zh-CN': '剩余 {free} / 共 {limit}', en: '{free} free of {limit}' },
  spaceUnknown: { 'zh-CN': '用量暂不可用', en: 'Usage unavailable' },
  uploadsPaused: { 'zh-CN': '云端上传已暂停', en: 'Cloud uploads paused' },
  shareManage: { 'zh-CN': '管理分享链接', en: 'Manage share links' },
  shareCreate: { 'zh-CN': '创建分享链接', en: 'Create share link' },
  shareRotate: { 'zh-CN': '重新生成链接', en: 'Regenerate link' },
  shareRevoke: { 'zh-CN': '停止分享', en: 'Stop sharing' },
  shareCopy: { 'zh-CN': '复制链接', en: 'Copy link' },
  shareCopied: { 'zh-CN': '链接已复制', en: 'Link copied' },
  shareEmpty: { 'zh-CN': '没有有效的分享链接。', en: 'No active share links.' },
  shareConfirm: {
    'zh-CN': '持链接者能查看、保存或转发当前云端正文和已上传的配图，之后同步的正文和配图也会公开。',
    en: 'Anyone with the link can view, save or forward the cloud note and its uploaded images, including future synced text and images.',
  },
  shareResetConfirm: {
    'zh-CN': '重置后，旧链接将失效。',
    en: 'The old link will stop working after the reset.',
  },
  shareExpires: { 'zh-CN': '有效期', en: 'Expires after' },
  shareDays: { 'zh-CN': '{days} 天', en: '{days} days' },
  shareUntil: { 'zh-CN': '到期时间 {time}', en: 'Expires {time}' },
  shareRefresh: { 'zh-CN': '刷新', en: 'Refresh' },
  shareUnknown: {
    'zh-CN': '分享现状尚未确认，请刷新。',
    en: 'Share status is unconfirmed. Refresh to check.',
  },
  shareChanged: {
    'zh-CN': '云端版本或授权已变化，请刷新后重新确认。',
    en: 'The cloud version or share changed. Refresh and confirm again.',
  },
  shareUnavailable: {
    'zh-CN': '这条笔记当前无法分享。',
    en: 'This note is unavailable for sharing.',
  },
  shareSaving: { 'zh-CN': '正在保存当前内容…', en: 'Saving your changes…' },
  shareAwaiting: {
    'zh-CN': '正在等待云端同步，完成后即可分享。',
    en: 'Waiting for sync. Sharing will be available when it finishes.',
  },
  shareReview: {
    'zh-CN': '笔记版本已变化，请返回查看后再分享。',
    en: 'The note has changed. Review it before sharing.',
  },
  shareSaveFailed: {
    'zh-CN': '保存未成功，请返回编辑器重试。',
    en: 'Save failed. Return to the editor and retry.',
  },
  shareSyncFailed: {
    'zh-CN': '同步未完成，请检查同步状态后重试。',
    en: 'Sync could not finish. Check sync status and retry.',
  },
  shareActive: { 'zh-CN': '正在分享', en: 'Sharing active' },
  shareVisibility: {
    'zh-CN': '持链接者可以查看当前笔记和之后同步的修改。',
    en: 'Anyone with this link can see the note and future synced edits.',
  },
  shareImageHelp: { 'zh-CN': '图片不可见？', en: 'Images not visible?' },
  sharePending: {
    'zh-CN': '笔记尚未同步到云端，请同步后重试。',
    en: 'The note is still syncing. Try again after it has synced.',
  },
  shareLimit: {
    'zh-CN': '此账号已达到分享数量上限。',
    en: 'This account has reached its share limit.',
  },
  markdownLint: { 'zh-CN': 'Markdown 格式检查', en: 'Markdown style checks' },
  splitScrollSync: { 'zh-CN': '对照同步滚动', en: 'Sync split scrolling' },
  lintHelp: {
    'zh-CN': '离线检查并提示格式问题，不自动修改正文。',
    en: 'Offline style suggestions. Your text is never changed automatically.',
  },
  lintCheck: { 'zh-CN': '检查一次', en: 'Check once' },
  lintProblems: { 'zh-CN': '格式提示', en: 'Style suggestions' },
  lintPending: { 'zh-CN': '等待检查', en: 'Waiting to check' },
  lintChecking: { 'zh-CN': '正在检查', en: 'Checking' },
  lintPaused: { 'zh-CN': '大笔记已暂停实时检查', en: 'Live checks paused for this large note' },
  lintFailed: { 'zh-CN': '检查未完成，可重试', en: 'Check did not complete. Try again.' },
  lintClear: { 'zh-CN': '没有格式提示', en: 'No style suggestions' },
  lintTruncated: { 'zh-CN': '仅显示前 200 条提示', en: 'Only the first 200 suggestions are shown' },
  close: { 'zh-CN': '关闭', en: 'Close' },
  helpTitle: { 'zh-CN': '查看说明', en: 'Help' },
  spaceSettings: { 'zh-CN': '空间设置', en: 'Space settings' },
  signInTitle: { 'zh-CN': '登录', en: 'Sign in' },
  addAccount: { 'zh-CN': '添加账号', en: 'Add account' },
  authSpaceChanged: {
    'zh-CN': '空间已变化，请重新打开登录入口。',
    en: 'Space changed. Reopen sign-in.',
  },
  selectAllShort: { 'zh-CN': '全选', en: 'All' },
  undoShort: { 'zh-CN': '撤销', en: 'Undo' },
  trashNotice: { 'zh-CN': '已将 {total} 条笔记移入回收站', en: 'Moved {total} to trash' },
  restoredNotice: { 'zh-CN': '已恢复 {total} 条 · 撤销', en: 'Restored {total} · Undo' },
  selectShort: { 'zh-CN': '选择', en: 'Select' },
  selectNotes: { 'zh-CN': '选择笔记', en: 'Select notes' },
  selectAll: { 'zh-CN': '全选当前结果', en: 'Select all results' },
  selectedCount: { 'zh-CN': '已选择 {count} 条', en: '{count} selected' },
  batchResult: {
    'zh-CN': '已移入回收站 {count} 条 · 失败 {failed} 条',
    en: '{count} moved to trash · {failed} failed',
  },
  undoTrash: { 'zh-CN': '撤销删除', en: 'Undo deletion' },
  undoResult: {
    'zh-CN': '已恢复 {count} 条 · 失败 {failed} 条',
    en: '{count} restored · {failed} failed',
  },
  batchPurged: {
    'zh-CN': '已彻底删除 {purged} 条 · 待同步 {pending} 条',
    en: 'Permanently deleted {purged} · {pending} pending sync',
  },
  batchPurgedFailed: {
    'zh-CN': '已彻底删除 {purged} 条 · 待同步 {pending} 条 · 失败 {failed} 条',
    en: 'Permanently deleted {purged} · {pending} pending · {failed} failed',
  },
  batchPurgedLocal: { 'zh-CN': '已彻底删除 {count} 条', en: 'Permanently deleted {count} notes' },
  batchPurgedLocalFailed: {
    'zh-CN': '已彻底删除 {count} 条 · 失败 {failed} 条',
    en: 'Permanently deleted {count} notes · {failed} failed',
  },
  importNote: { 'zh-CN': '导入笔记', en: 'Import note' },
  chooseImportFile: { 'zh-CN': '选择文件', en: 'Choose file' },
  importFileRequirement: {
    'zh-CN': '每次可选择一个 UTF-8 Markdown（.md）文件。',
    en: 'Choose one UTF-8 Markdown (.md) file at a time.',
  },
  importedMarkdown: { 'zh-CN': '已导入到 {space}', en: 'Imported into {space}' },
  importCloud: {
    'zh-CN': '导入后会同步到该账号的其他设备。',
    en: 'After import, the note will sync to the other devices on this account.',
  },
  importInvalid: {
    'zh-CN': '请选择有效的 UTF-8 Markdown 文件。',
    en: 'Choose a valid UTF-8 Markdown file.',
  },
  importEmpty: { 'zh-CN': 'Markdown 文件内容为空。', en: 'The Markdown file is empty.' },
  importReadFailed: {
    'zh-CN': '无法读取文件，请检查权限并重新选择。',
    en: 'Could not read the file. Check permissions and select it again.',
  },
  updatesTab: { 'zh-CN': '软件更新', en: 'Updates' },
  cancel: { 'zh-CN': '取消', en: 'Cancel' },
  showNoteList: { 'zh-CN': '显示笔记列表', en: 'Show note list' },
  hideNoteList: { 'zh-CN': '隐藏笔记列表', en: 'Hide note list' },
  purgeNote: { 'zh-CN': '彻底删除', en: 'Delete permanently' },
  purgeConfirm: { 'zh-CN': '彻底删除这条笔记？', en: 'Permanently delete this note?' },
  purgeConfirmBatch: {
    'zh-CN': '彻底删除 {count} 条笔记？',
    en: 'Permanently delete {count} notes?',
  },
  purgeHelp: {
    'zh-CN':
      '应用内无法恢复。账号笔记将在其他设备联网后同步删除；既有历史、备份及已导出文件不会追溯清理。',
    en: 'This cannot be restored in the app. Account notes are removed on other devices when they sync. Existing history, backups and exported files are retained.',
  },
  purgeHelpBatch: {
    'zh-CN':
      '应用内无法恢复。账号笔记将在其他设备联网后同步删除；既有历史、备份及已导出文件不会追溯清理。',
    en: 'These cannot be restored in the app. Account notes are removed on other devices when they sync. Existing history, backups and exported files are retained.',
  },
  purgePending: { 'zh-CN': '待彻底删除 · 联网同步后完成', en: 'Permanent deletion pending sync' },
  purgeRejected: {
    'zh-CN': '彻底删除未执行，笔记已发生变化，请检查后重新确认。',
    en: 'Permanent deletion was not completed because the note changed. Review it before confirming again.',
  },
  notePurged: {
    'zh-CN': '笔记已被彻底删除。未保存文字可复制或另存新笔记。',
    en: 'This note was permanently deleted. Copy any unsaved text or save it as a new note.',
  },
  purgeRequested: { 'zh-CN': '已提交彻底删除请求。', en: 'Permanent deletion requested.' },
  purgeDone: { 'zh-CN': '笔记已彻底删除。', en: 'Note permanently deleted.' },
  closeToQuitHelp: { 'zh-CN': '关闭窗口会保存并退出。', en: 'Closing saves and exits.' },
  navigation: { 'zh-CN': '导航', en: 'Navigation' },
  moreActions: { 'zh-CN': '更多操作', en: 'More actions' },
  noteActions: { 'zh-CN': '笔记操作', en: 'Note actions' },
  settingsSections: { 'zh-CN': '设置分类', en: 'Settings sections' },
  searchNotes: { 'zh-CN': '搜索笔记', en: 'Search notes' },
  noNotesYet: { 'zh-CN': '暂无笔记', en: 'No notes yet' },
  emptyNoteTitle: { 'zh-CN': '空白笔记', en: 'Empty note' },
  draftShort: { 'zh-CN': '草稿', en: 'Draft' },
  statusDetails: { 'zh-CN': '保存与同步状态', en: 'Save & sync status' },
  refreshDelayed: { 'zh-CN': '状态待更新', en: 'Status pending' },
  refreshRetrying: {
    'zh-CN': '暂时无法更新状态，正在重试。',
    en: 'Could not refresh the current status. Retrying.',
  },
  lastRefreshError: {
    'zh-CN': '最近的后台存储错误',
    en: 'Last background storage error',
  },
  readStatus: { 'zh-CN': '读取状态', en: 'Reading status' },
  readList: { 'zh-CN': '读取笔记列表', en: 'Reading the note list' },
  readNote: { 'zh-CN': '读取笔记', en: 'Reading a note' },
  localStatus: { 'zh-CN': '本地保存', en: 'Local save' },
  cloudStatus: { 'zh-CN': '云端同步', en: 'Cloud sync' },
  syncNow: { 'zh-CN': '立即同步', en: 'Sync now' },
  bootstrapTitle: { 'zh-CN': '正在初始化云笔记', en: 'Setting up cloud notes' },
  bootstrapPreparing: { 'zh-CN': '正在准备…', en: 'Preparing…' },
  bootstrapDownloading: { 'zh-CN': '正在下载当前笔记…', en: 'Downloading current notes…' },
  bootstrapCatchingUp: { 'zh-CN': '正在接收下载期间的变更…', en: 'Catching up on changes…' },
  bootstrapLegacy: {
    'zh-CN': '正在以兼容方式加载；完成后统一显示。',
    en: 'Using compatibility sync. Notes will appear when ready.',
  },
  bootstrapRetryWait: { 'zh-CN': '等待网络或服务器重试。', en: 'Waiting to retry.' },
  bootstrapPaused: { 'zh-CN': '初始化已暂停。', en: 'Setup paused.' },
  bootstrapFailed: {
    'zh-CN': '初始化未完成，请重试或重新登录。',
    en: 'Setup did not finish. Retry or sign in again.',
  },
  bootstrapCancel: { 'zh-CN': '暂停并返回本机笔记', en: 'Pause and return to local notes' },
  desktopDevice: { 'zh-CN': '{platform} 桌面', en: '{platform} Desktop' },
  localOnly: {
    'zh-CN': '仅本机',
    en: 'Local only',
  },
  pending: {
    'zh-CN': '待同步 · {count}',
    en: 'Pending · {count}',
  },
  syncing: {
    'zh-CN': '正在同步',
    en: 'Syncing',
  },
  synced: {
    'zh-CN': '已同步',
    en: 'Synced',
  },
  offline: {
    'zh-CN': '离线 · 本地可用',
    en: 'Offline · available locally',
  },
  authRequired: {
    'zh-CN': '需重新登录',
    en: 'Sign in again',
  },
  recoveryRequired: {
    'zh-CN': '需恢复处理',
    en: 'Recovery required',
  },
  syncFailed: {
    'zh-CN': '同步失败',
    en: 'Sync failed',
  },
  opening: {
    'zh-CN': '正在打开',
    en: 'Opening',
  },
  untitled: {
    'zh-CN': '无标题',
    en: 'Untitled',
  },
  noRecord: {
    'zh-CN': '尚无记录',
    en: 'No record yet',
  },
  excerptEmpty: {
    'zh-CN': '静静记录，随时回来。',
    en: 'Your notes are here whenever you return.',
  },
  profileChanged: {
    'zh-CN': '当前核心空间已变化。此处输入仍保留，请先导出草稿，再进入当前空间。',
    en: 'The active space has changed. Your input is kept here. Export this draft before entering the current space.',
  },
  conflictOpened: {
    'zh-CN': '当前修改已保留为冲突副本，已为你打开。',
    en: 'Your changes were kept as a conflict copy, now open.',
  },
  recoveryReadOnlyError: {
    'zh-CN': '恢复空间只读，请在“备份与恢复”中复制需要保留的笔记。',
    en: 'Recovery spaces are read-only. Copy the notes you need under Backup & restore.',
  },
  profileSwitched: {
    'zh-CN': '已切换空间；各空间的数据相互独立。',
    en: 'Space switched. Each space keeps its own data.',
  },
  registered: {
    'zh-CN': '注册成功，已进入账号空间。',
    en: 'Account created. Your account space is open.',
  },
  signedIn: {
    'zh-CN': '登录成功，已进入账号空间。',
    en: 'Signed in. Your account space is open.',
  },
  imported: {
    'zh-CN': '已复制 {count} 条笔记；来源空间保留原文。',
    en: 'Copied {count} notes. Originals remain in the source space.',
  },
  loggedOut: {
    'zh-CN': '已注销，账号本地内容仍保留。',
    en: 'Signed out. Local account notes are kept.',
  },
  loggedOutOffline: {
    'zh-CN': '已在本机注销。远程吊销尚未完成，请从另一台已登录设备吊销本设备。',
    en: 'Signed out locally. Remote revocation is pending. Revoke this device from another signed-in device.',
  },
  movedToTrash: {
    'zh-CN': '已移到回收站，正文将保留。',
    en: 'Moved to trash. Content is kept.',
  },
  restored: {
    'zh-CN': '已恢复笔记。',
    en: 'Note restored.',
  },
  previewChanged: {
    'zh-CN': '预览内容已更新，请再次点击当前任务。',
    en: 'The preview changed. Click the current task again.',
  },
  exported: {
    'zh-CN': '已导出 ZIP：{path}',
    en: 'ZIP exported: {path}',
  },
  noteExported: {
    'zh-CN': '笔记已导出：{path}',
    en: 'Note exported: {path}',
  },
  rescued: {
    'zh-CN': '当前文字已保全为 Markdown：{path}',
    en: 'Current text saved as Markdown: {path}',
  },
  copied: {
    'zh-CN': '已复制当前编辑文字。',
    en: 'Current text copied.',
  },
  revokedNotice: {
    'zh-CN': '已吊销设备。设备本地内容保留，下一次联网时停止同步。',
    en: 'Device revoked. Its local content is kept; syncing stops on its next connection.',
  },
  newNote: {
    'zh-CN': '新建笔记',
    en: 'New note',
  },
  workspace: {
    'zh-CN': '工作空间',
    en: 'Workspace',
  },
  allNotes: {
    'zh-CN': '全部笔记',
    en: 'All notes',
  },
  trash: {
    'zh-CN': '回收站',
    en: 'Trash',
  },
  exportTrashZip: {
    'zh-CN': '导出回收站 (ZIP)',
    en: 'Export trash (ZIP)',
  },
  exportNotes: {
    'zh-CN': '导出笔记',
    en: 'Export notes',
  },
  exportNoteSetZip: {
    'zh-CN': '导出笔记 (ZIP)',
    en: 'Export notes (ZIP)',
  },
  settings: {
    'zh-CN': '账号与设置',
    en: 'Account & settings',
  },
  localSpace: {
    'zh-CN': '本机空间',
    en: 'Local space',
  },
  recoverySpace: {
    'zh-CN': '恢复保全空间',
    en: 'Recovery space',
  },
  recoveryShort: {
    'zh-CN': '恢复空间',
    en: 'Recovery',
  },
  localShort: {
    'zh-CN': '本地',
    en: 'Local',
  },
  accountSpace: {
    'zh-CN': '账号空间',
    en: 'Account space',
  },
  openingEllipsis: {
    'zh-CN': '正在打开…',
    en: 'Opening…',
  },
  localTagline: {
    'zh-CN': '文字先留在你身边',
    en: 'Your words stay with you',
  },
  noteList: {
    'zh-CN': '笔记列表',
    en: 'Note list',
  },
  records: {
    'zh-CN': '{count} 条记录',
    en: '{count} notes',
  },
  matches: {
    'zh-CN': '{count} 条匹配',
    en: '{count} matches',
  },
  refreshList: {
    'zh-CN': '刷新列表',
    en: 'Refresh note list',
  },
  refresh: {
    'zh-CN': '刷新',
    en: 'Refresh',
  },
  searchCurrent: {
    'zh-CN': '搜索当前空间笔记',
    en: 'Search notes in the current space',
  },
  searchPlaceholder: {
    'zh-CN': '搜索文字…',
    en: 'Search notes…',
  },
  localBadge: {
    'zh-CN': '本地',
    en: 'Local',
  },
  trashContext: {
    'zh-CN': '内容一直保留，随时可以恢复',
    en: 'Content is kept and can be restored anytime',
  },
  searchContext: {
    'zh-CN': '字面匹配 · 支持中文短词',
    en: 'Literal matching · short Chinese queries supported',
  },
  recentNotes: {
    'zh-CN': '最近记录',
    en: 'Recent notes',
  },
  conflictCopy: {
    'zh-CN': '冲突副本',
    en: 'Conflict copy',
  },
  pendingShort: {
    'zh-CN': '待同步',
    en: 'Pending',
  },
  noSearchResults: {
    'zh-CN': '没有找到笔记',
    en: 'No notes found',
  },
  emptyTrash: {
    'zh-CN': '回收站是空的',
    en: 'Trash is empty',
  },
  emptyNotes: {
    'zh-CN': '这里，等待第一个念头',
    en: 'A place for your first thought',
  },
  searchHelp: {
    'zh-CN': '试试更短的文字，或清空搜索。',
    en: 'Try a shorter query or clear the search.',
  },
  trashHelp: {
    'zh-CN': '删除的笔记会留在这里。',
    en: 'Deleted notes stay here.',
  },
  emptyHelp: {
    'zh-CN': '点击新建，或者直接在右侧开始写。',
    en: 'Create a note or start writing on the right.',
  },
  noteEditor: {
    'zh-CN': '笔记编辑器',
    en: 'Note editor',
  },
  localNotes: {
    'zh-CN': '本机笔记',
    en: 'Local notes',
  },
  newDraft: {
    'zh-CN': '新草稿',
    en: 'New draft',
  },
  sync: {
    'zh-CN': '同步',
    en: 'Sync',
  },
  trayUnavailable: {
    'zh-CN': '系统托盘不可用，关闭窗口会先保存并退出；你可以从应用菜单重新打开。',
    en: 'The system tray is unavailable. Closing saves and exits; reopen from your application menu.',
  },
  keyringUnavailable: {
    'zh-CN': '凭据仅保留在本次会话，重启后需重新登录；笔记保存在本机。',
    en: 'Credentials last for this session only; sign in again after restarting. Notes are stored locally.',
  },
  signInAgainHelp: {
    'zh-CN': '此设备需重新登录，本地编辑和导出继续可用。',
    en: 'Sign in again on this device. Local editing and export remain available.',
  },
  signInAgain: {
    'zh-CN': '重新登录',
    en: 'Sign in again',
  },
  recoveryHelp: {
    'zh-CN': '服务器恢复代次变化，旧数据已保全。请在设置中查看恢复空间并选择复制。',
    en: 'The server recovery epoch changed. Previous data is preserved. Review recovery spaces in settings and choose what to copy.',
  },
  view: {
    'zh-CN': '查看',
    en: 'View',
  },
  readOnlyHelp: {
    'zh-CN': '恢复空间只读。先导出保全，或切回账号空间后明确选择复制。',
    en: 'This recovery space is read-only. Export a copy, or switch to the account space and choose to copy.',
  },
  dismiss: {
    'zh-CN': '收起消息',
    en: 'Dismiss message',
  },
  inputPreserved: {
    'zh-CN': '当前输入仍保留在内存中',
    en: 'Your input is still kept in memory',
  },
  generationHelp: {
    'zh-CN': '本机版本已变化，另存副本可保留双方内容。',
    en: 'The local version changed. Save a copy to keep both versions.',
  },
  saveHelp: {
    'zh-CN': '请重试保存，或先复制、导出此处文字。',
    en: 'Retry saving, or copy or export your current text first.',
  },
  saveAsCopy: {
    'zh-CN': '另存为新笔记',
    en: 'Save as a new note',
  },
  retrySave: {
    'zh-CN': '重试保存',
    en: 'Retry saving',
  },
  copyText: {
    'zh-CN': '复制文字',
    en: 'Copy text',
  },
  copyMarkdownSource: { 'zh-CN': '复制 Markdown', en: 'Copy Markdown' },
  markdownOnlyMatch: {
    'zh-CN': '匹配位于 Markdown 原文',
    en: 'Match in Markdown source only',
  },
  rescueSwitch: {
    'zh-CN': '导出草稿并进入当前空间',
    en: 'Export draft and enter current space',
  },
  exportCurrent: {
    'zh-CN': '导出当前文字',
    en: 'Export current text',
  },
  exportCurrentNote: {
    'zh-CN': '导出当前笔记',
    en: 'Export current note',
  },
  finishComposition: {
    'zh-CN': '请完成输入法组合后再导出，当前文字已保留。',
    en: 'Finish composing before exporting. Your current text is kept.',
  },
  staleDelete: {
    'zh-CN': '删除未执行，内容已保留为冲突副本。',
    en: 'Deletion was not applied. Content was kept as a conflict copy.',
  },
  conflictHelp: {
    'zh-CN': '修改与另一版本相遇，两份内容都已保留。',
    en: 'These changes met another version. Both versions are kept.',
  },
  conflictSource: {
    'zh-CN': '来源：{name} · {time}',
    en: 'From: {name} · {time}',
  },
  originalNote: {
    'zh-CN': '原笔记：{id}',
    en: 'Original note: {id}',
  },
  deletedHelp: {
    'zh-CN': '此笔记在回收站中。恢复后可以继续编辑。',
    en: 'This note is in trash. Restore it to keep editing.',
  },
  restoreNote: {
    'zh-CN': '恢复笔记',
    en: 'Restore note',
  },
  editorMode: {
    'zh-CN': '编辑模式',
    en: 'Editor mode',
  },
  source: {
    'zh-CN': '源码',
    en: 'Source',
  },
  preview: {
    'zh-CN': '预览',
    en: 'Preview',
  },
  split: {
    'zh-CN': '对照',
    en: 'Split',
  },
  outlineTitle: { 'zh-CN': '目录', en: 'Outline' },
  outlineEmpty: { 'zh-CN': '暂无标题', en: 'No headings' },
  moveToTrash: {
    'zh-CN': '移到回收站',
    en: 'Move to trash',
  },
  openingLocal: {
    'zh-CN': '正在打开本机空间…',
    en: 'Opening local space…',
  },
  openFailed: {
    'zh-CN': '无法打开本机空间。',
    en: 'Could not open local space.',
  },
  retry: {
    'zh-CN': '重试',
    en: 'Retry',
  },
  readingPreview: {
    'zh-CN': '阅读预览',
    en: 'Reading preview',
  },
  safePreview: {
    'zh-CN': '安全 Markdown 预览',
    en: 'Safe Markdown preview',
  },
  previewEmptyTitle: {
    'zh-CN': '为想法留一处安静的地方',
    en: 'A quiet place for your thoughts',
  },
  previewEmptyHelp: {
    'zh-CN': '切到源码，写下第一行。它会自动保存到这台设备。',
    en: 'Switch to source and write your first line. It saves automatically on this device.',
  },
  characters: {
    'zh-CN': '{count} 字符',
    en: '{count} characters',
  },
  saveFailed: {
    'zh-CN': '保存失败',
    en: 'Save failed',
  },
  saving: {
    'zh-CN': '保存中',
    en: 'Saving',
  },
  saved: {
    'zh-CN': '已保存到本机',
    en: 'Saved locally',
  },
  blankDraft: {
    'zh-CN': '空白草稿',
    en: 'Blank draft',
  },
  settingsTagline: {
    'zh-CN': '你的文字，你的空间',
    en: 'Your words, your space',
  },
  closeSettings: {
    'zh-CN': '关闭设置',
    en: 'Close settings',
  },
  accountTab: {
    'zh-CN': '空间与账号',
    en: 'Spaces & accounts',
  },
  devicesTab: {
    'zh-CN': '登录设备',
    en: 'Devices',
  },
  dataTab: {
    'zh-CN': '数据与导出',
    en: 'Data & export',
  },
  appearanceTab: {
    'zh-CN': '偏好设置',
    en: 'Preferences',
  },
  currentSpace: {
    'zh-CN': '当前空间',
    en: 'Current space',
  },
  localAvatar: {
    'zh-CN': '本',
    en: 'L',
  },
  cloudAvatar: {
    'zh-CN': '云',
    en: 'C',
  },
  localPrivate: {
    'zh-CN': '独立本机空间 · 不自动上传',
    en: 'Separate local space · no automatic upload',
  },
  logout: {
    'zh-CN': '注销',
    en: 'Sign out',
  },
  readOnly: {
    'zh-CN': '只读保全',
    en: 'Read-only archive',
  },
  loginOther: {
    'zh-CN': '登录其他账号',
    en: 'Sign in to another account',
  },
  registerInvite: {
    'zh-CN': '使用邀请码注册',
    en: 'Register with an invitation',
  },
  registerLink: {
    'zh-CN': '注册账号',
    en: 'Create account',
  },
  loginLink: {
    'zh-CN': '已有账号，登录',
    en: 'Have an account? Sign in',
  },
  serverAddress: {
    'zh-CN': '服务器地址',
    en: 'Server address',
  },
  debugServerHelp: {
    'zh-CN': '调试构建允许显式 HTTP；生产请使用 HTTPS。',
    en: 'Debug builds allow explicit HTTP. Use HTTPS in production.',
  },
  serverHelp: {
    'zh-CN': '使用你的 HTTPS 服务端地址。',
    en: 'Use your HTTPS server address.',
  },
  username: {
    'zh-CN': '用户名',
    en: 'Username',
  },
  deviceName: {
    'zh-CN': '设备名称',
    en: 'Device name',
  },
  devicePlaceholder: {
    'zh-CN': '例如：家里的电脑',
    en: 'For example: Home computer',
  },
  password: {
    'zh-CN': '密码',
    en: 'Password',
  },
  passwordPlaceholder: {
    'zh-CN': '12～128 个字符',
    en: '12–128 characters',
  },
  invite: {
    'zh-CN': '邀请码',
    en: 'Invitation code',
  },
  invitePlaceholder: {
    'zh-CN': '由服务器管理员提供',
    en: 'Provided by the server administrator',
  },
  accountHelp: {
    'zh-CN': '登录后进入独立账号空间。本机笔记保留，只有你明确选择导入时才复制到账号。',
    en: 'Signing in opens a separate account space. Local notes stay here and are copied only when you choose to import.',
  },
  processing: {
    'zh-CN': '正在处理…',
    en: 'Working…',
  },
  loginSubmit: {
    'zh-CN': '登录并进入账号空间',
    en: 'Sign in and open account space',
  },
  registerSubmit: {
    'zh-CN': '注册并进入账号空间',
    en: 'Register and open account space',
  },
  devicesHelp: {
    'zh-CN': '吊销会停止设备后续联网同步，设备上的本地内容仍保留。',
    en: 'Revoking a device stops future syncing. Its local content is kept.',
  },
  devicesNeedAccount: {
    'zh-CN': '进入账号空间后，可以查看和管理设备。',
    en: 'Open an account space to view and manage devices.',
  },
  devicesLoading: { 'zh-CN': '正在加载设备…', en: 'Loading devices…' },
  devicesRefreshing: { 'zh-CN': '正在刷新设备…', en: 'Refreshing devices…' },
  devicesRefreshFailed: {
    'zh-CN': '设备列表刷新失败。',
    en: 'Could not refresh devices.',
  },
  devicesStale: { 'zh-CN': '未刷新', en: 'Not refreshed' },
  revokeFailed: {
    'zh-CN': '吊销未完成，请重试。',
    en: 'Revocation did not finish. Try again.',
  },
  revokedAndRelogin: {
    'zh-CN': '已吊销当前设备，需重新登录。本地编辑与导出继续可用。',
    en: 'This device was revoked. Sign in again. Local editing and export remain available.',
  },
  currentDevice: {
    'zh-CN': '当前设备',
    en: 'This device',
  },
  revokedAt: {
    'zh-CN': '已吊销 · {time}',
    en: 'Revoked · {time}',
  },
  lastActive: {
    'zh-CN': '最近活动 · {time}',
    en: 'Last active · {time}',
  },
  expiresAt: {
    'zh-CN': '有效期至 {time}',
    en: 'Expires {time}',
  },
  revoked: {
    'zh-CN': '已吊销',
    en: 'Revoked',
  },
  revoke: {
    'zh-CN': '吊销',
    en: 'Revoke',
  },
  noDevices: {
    'zh-CN': '暂无设备记录。',
    en: 'No device records.',
  },
  reload: {
    'zh-CN': '重新读取',
    en: 'Reload',
  },
  exportSpace: {
    'zh-CN': '导出当前空间',
    en: 'Export current space',
  },
  exportHelp: {
    'zh-CN': '先保存当前输入，再将 Markdown 与清单导出为 ZIP。已有文件不会被覆盖。',
    en: 'Save current input first, then export Markdown and its manifest as a ZIP. Existing files are never overwritten.',
  },
  exportDeleted: {
    'zh-CN': '导出回收站内容',
    en: 'Export trash contents',
  },
  exportActive: {
    'zh-CN': '导出全部未删除笔记',
    en: 'Export all active notes',
  },
  copySpace: {
    'zh-CN': '复制本机或恢复空间',
    en: 'Copy local or recovery notes',
  },
  copySpaceHelp: {
    'zh-CN':
      '复制会生成新的笔记 ID，保留原笔记，并在同步时将副本上传到下方账号。重复复制同一保存代次不会生成重复笔记。以后对原笔记的修改不会影响副本。',
    en: 'Copying creates new note IDs and keeps the originals. Sync uploads the copies to the account shown below. Copying the same saved revision again creates no duplicates. Later edits to the originals leave the copies unchanged.',
  },
  sourceSpace: {
    'zh-CN': '来源空间',
    en: 'Source space',
  },
  targetSpace: {
    'zh-CN': '目标：{name} · {server}',
    en: 'Target: {name} · {server}',
  },
  copyToAccount: {
    'zh-CN': '复制并同步到此账号',
    en: 'Copy and sync to this account',
  },
  noteCountSuffix: {
    'zh-CN': '（{count} 条）',
    en: ' ({count} notes)',
  },
  copyNeedAccount: {
    'zh-CN': '先进入目标账号空间，再选择复制来源。',
    en: 'Open the destination account space, then choose a source.',
  },
  syncDetails: {
    'zh-CN': '本地与云端状态',
    en: 'Local & cloud status',
  },
  currentStatus: {
    'zh-CN': '当前状态',
    en: 'Current status',
  },
  lastSync: {
    'zh-CN': '最近成功同步',
    en: 'Last successful sync',
  },
  closeBehavior: {
    'zh-CN': '窗口关闭行为',
    en: 'On window close',
  },
  hideAfterSave: {
    'zh-CN': '保存成功后进入托盘',
    en: 'Save, then hide to tray',
  },
  quitAfterSave: {
    'zh-CN': '保存成功后退出',
    en: 'Save, then exit',
  },
  clientVersion: {
    'zh-CN': '客户端版本',
    en: 'Client version',
  },
  importTitle: {
    'zh-CN': '带上本机的记录？',
    en: 'Bring your local notes?',
  },
  importCount: {
    'zh-CN': '有 {count} 条本机笔记可以复制到',
    en: 'Copy {count} local notes to',
  },
  importHelp: {
    'zh-CN': '原笔记留在本机。复制后的内容会同步到 {server}，之后两份内容各自独立。',
    en: 'Original notes stay on this device. Copies sync to {server}; the two versions remain independent.',
  },
  importLater: {
    'zh-CN': '暂不导入',
    en: 'Not now',
  },
  importSubmit: {
    'zh-CN': '导入 {count} 条本机笔记',
    en: 'Import {count} local notes',
  },
  language: {
    'zh-CN': '语言',
    en: 'Language',
  },
  followSystem: {
    'zh-CN': '跟随系统',
    en: 'Follow system',
  },
  appearance: {
    'zh-CN': '外观',
    en: 'Appearance',
  },
  light: {
    'zh-CN': '浅色',
    en: 'Light',
  },
  dark: {
    'zh-CN': '深色',
    en: 'Dark',
  },
  timeZone: {
    'zh-CN': '显示时区',
    en: 'Display time zone',
  },
  shanghai: {
    'zh-CN': '上海 · UTC+08:00',
    en: 'Shanghai · UTC+08:00',
  },
  utc: {
    'zh-CN': 'UTC · UTC+00:00',
    en: 'UTC · UTC+00:00',
  },
  preferencesHelp: {
    'zh-CN': '偏好仅保存在此设备，不更改笔记、账号数据或系统设置。',
    en: 'Preferences stay on this device and do not change notes, account data, or system settings.',
  },
  preferencesFailed: {
    'zh-CN': '无法保存本机偏好，请检查应用存储权限。',
    en: 'Could not save preferences. Check application storage permissions.',
  },
  importPreferences: { 'zh-CN': '导入偏好', en: 'Import preferences' },
  inspectStorage: { 'zh-CN': '检查本机存储', en: 'Inspect local storage' },
  exportPreferences: { 'zh-CN': '导出偏好', en: 'Export preferences' },
  preferencesImported: { 'zh-CN': '已导入偏好', en: 'Preferences imported' },
  preferencesExported: { 'zh-CN': '已导出偏好', en: 'Preferences exported' },
  preferencesInvalid: {
    'zh-CN': '偏好文件格式或版本无效。',
    en: 'Invalid preferences format or version.',
  },
  preferencesTooLarge: {
    'zh-CN': '偏好文件超过 64 KiB。',
    en: 'The preferences file exceeds 64 KiB.',
  },
  preferencesTargetExists: {
    'zh-CN': '目标文件已存在，请选择新文件名。',
    en: 'The target exists. Choose a new filename.',
  },
  preferencesBusy: {
    'zh-CN': '请等待当前更新操作完成。',
    en: 'Wait for the current update operation to finish.',
  },
  editorPlaceholder: {
    'zh-CN': '开始书写…',
    en: 'Start writing…',
  },
  imageLabel: {
    'zh-CN': '图片',
    en: 'Image',
  },
  imageBlocked: {
    'zh-CN': '已禁止自动加载',
    en: 'Automatic loading blocked',
  },
  attachmentPreparing: { 'zh-CN': '正在准备图片…', en: 'Preparing image…' },
  previewRetry: { 'zh-CN': '重试加载图片', en: 'Retry loading image' },
  attachmentInvalid: { 'zh-CN': '无效的图片引用', en: 'Invalid image reference' },
  attachmentInsert: { 'zh-CN': '插入图片', en: 'Insert image' },
  attachmentLoad: { 'zh-CN': '加载图片', en: 'Load image' },
  viewImage: { 'zh-CN': '查看大图', en: 'View full image' },
  imageActions: { 'zh-CN': '图片操作', en: 'Image actions' },
  imageOpenLink: { 'zh-CN': '打开链接', en: 'Open link' },
  imagePrevious: { 'zh-CN': '上一张', en: 'Previous image' },
  imageNext: { 'zh-CN': '下一张', en: 'Next image' },
  imageZoomIn: { 'zh-CN': '放大', en: 'Zoom in' },
  imageZoomOut: { 'zh-CN': '缩小', en: 'Zoom out' },
  imageFit: { 'zh-CN': '适应窗口', en: 'Fit to window' },
  imageActual: { 'zh-CN': '原始尺寸', en: 'Actual size' },
  imageCopy: { 'zh-CN': '复制图片', en: 'Copy image' },
  imageSave: { 'zh-CN': '图片另存为…', en: 'Save image as…' },
  imageDownload: { 'zh-CN': '下载图片', en: 'Download image' },
  imageInfo: { 'zh-CN': '图片信息', en: 'Image info' },
  imageDimensions: { 'zh-CN': '尺寸', en: 'Dimensions' },
  imagePixels: { 'zh-CN': '{width} × {height} 像素', en: '{width} × {height} px' },
  imageFormat: { 'zh-CN': '格式', en: 'Format' },
  imageSize: { 'zh-CN': '文件大小', en: 'File size' },
  imageBytes: { 'zh-CN': '{size} 字节', en: '{size} bytes' },
  imageLoading: { 'zh-CN': '正在加载图片…', en: 'Loading image…' },
  imageCopied: { 'zh-CN': '已复制图片', en: 'Image copied' },
  imageSaved: { 'zh-CN': '已保存图片', en: 'Image saved' },
  imageRequested: { 'zh-CN': '已请求下载', en: 'Download requested' },
  imageClipboardDenied: {
    'zh-CN': '剪贴板受限，可将图片保存到设备。',
    en: 'Clipboard unavailable. Save the image to your device instead.',
  },
  imageWriteFailed: {
    'zh-CN': '图片保存失败，请检查写入权限和可用空间。',
    en: 'Could not save the image. Check permissions and free space.',
  },
  imageOperationBusy: {
    'zh-CN': '正在处理图片，请稍后重试。',
    en: 'An image operation is in progress. Try again shortly.',
  },
  imageCopyIncomplete: { 'zh-CN': '少量笔记仍待复制', en: 'Some notes could not be copied' },
  imageCopyHelp: {
    'zh-CN':
      '{notes} 篇笔记未能完整复制，已识别 {images} 张无法随附的图片。可稍后重试或仅复制这些笔记的 Markdown。',
    en: '{notes} notes could not be copied in full. {images} images were identified as unavailable. Retry later or copy the Markdown only.',
  },
  imageCopyText: { 'zh-CN': '仅复制文字', en: 'Copy text only' },
  attachmentTransfers: { 'zh-CN': '图片传输', en: 'Image transfers' },
  attachmentQueue: {
    'zh-CN': '{uploads} 待上传，{downloads} 待下载，{stalled} 项等待重试或处理',
    en: '{uploads} to upload, {downloads} to download, {stalled} awaiting retry or attention',
  },
  leaveImagesTitle: { 'zh-CN': '有图片等待上传', en: 'Images are waiting to upload' },
  leaveImagesHelp: {
    'zh-CN':
      '有 {count} 张图片尚未确认云端副本。可先导出含回收站的笔记，或继续并将图片保留在此设备。',
    en: '{count} images have no confirmed cloud copy. Export notes including Trash, or continue and keep the images on this device.',
  },
  leaveImagesContinue: { 'zh-CN': '继续离开', en: 'Continue leaving' },
  attachmentRetry: { 'zh-CN': '重试图片下载', en: 'Retry image downloads' },
  attachmentUnavailable: { 'zh-CN': '图片暂不可用', en: 'Image unavailable' },
  attachmentReadFailed: { 'zh-CN': '无法读取所选图片。', en: 'Could not read the selected image.' },
  attachmentPendingLimit: {
    'zh-CN': '待上传图片已达本机上限，请同步后重试。',
    en: 'Pending images have reached the local limit. Sync and try again.',
  },
  attachmentFormat: { 'zh-CN': '请选择静态 JPEG 或 PNG。', en: 'Choose a static JPEG or PNG.' },
  attachmentResize: {
    'zh-CN': '图片超出大小或处理上限，请缩小后重试。',
    en: 'Image exceeds the size or processing limit. Resize it and retry.',
  },
  attachmentPosition: {
    'zh-CN': '无法在此位置插图，请检查编辑内容或选择普通正文。',
    en: 'Cannot insert an image here. Choose a position in ordinary Markdown text.',
  },
  attachmentLimit: {
    'zh-CN': '图片节点太多或正文过于复杂。',
    en: 'Too many images or the Markdown is too complex.',
  },
  attachmentColor: {
    'zh-CN': '图片已保存，去除颜色描述后可能略有色差。',
    en: 'Image saved. Removing its color information may change how it looks.',
  },
  searchIndexNotReady: {
    'zh-CN': '搜索索引尚未就绪，仍可打开和编辑笔记。',
    en: 'The search index is not ready. You can still open and edit notes.',
  },
  taskUncheck: {
    'zh-CN': '取消完成',
    en: 'Mark incomplete',
  },
  taskCheck: {
    'zh-CN': '标记完成',
    en: 'Mark complete',
  },
  invalidForm: {
    'zh-CN': '请检查服务器地址、用户名、密码、邀请码和设备名称。',
    en: 'Check the server address, username, password, invitation, and device name.',
  },
  invalidServer: {
    'zh-CN': '请输入不含账号信息的 HTTPS 服务器地址。',
    en: 'Enter an HTTPS server address without embedded credentials.',
  },
  invalidUsername: {
    'zh-CN': '用户名需为 3～32 个小写英文字母、数字、下划线或连字符，并以字母或数字开头。',
    en: 'Use 3–32 lowercase letters, digits, underscores, or hyphens, starting with a letter or digit.',
  },
  invalidPassword: {
    'zh-CN': '密码需为 12～128 个字符。',
    en: 'Use a password of 12–128 characters.',
  },
  invalidDevice: {
    'zh-CN': '设备名称不能为空，且不能超过 128 个字符。',
    en: 'Device name must contain 1–128 characters.',
  },
  missingInvite: {
    'zh-CN': '请输入邀请码。',
    en: 'Enter an invitation code.',
  },
  genericError: {
    'zh-CN': '操作未完成，请重试。',
    en: 'The operation could not be completed. Please try again.',
  },
  errorAuth: {
    'zh-CN': '用户名或密码不正确。',
    en: 'Incorrect username or password.',
  },
  errorAuthRequired: {
    'zh-CN': '登录已过期或设备已被吊销，请重新登录。本地笔记已保留。',
    en: 'Your session expired or this device was revoked. Sign in again. Local notes are kept.',
  },
  errorInvite: {
    'zh-CN': '邀请码无效、已使用或已过期。',
    en: 'The invitation is invalid, already used, or expired.',
  },
  errorUsername: {
    'zh-CN': '用户名已被使用。',
    en: 'This username is already taken.',
  },
  errorRate: {
    'zh-CN': '请求过于频繁，请稍后重试。',
    en: 'Too many requests. Try again later.',
  },
  errorDevice: {
    'zh-CN': '设备标识不可用，请重启应用后重试。',
    en: 'Device identity is unavailable. Restart the app and try again.',
  },
  errorRecovery: {
    'zh-CN': '服务器恢复代次已变化，本地内容已保全。请检查恢复空间。',
    en: 'The server recovery epoch changed. Local data is preserved. Review recovery spaces.',
  },
  errorCursor: {
    'zh-CN': '同步位置无效，本地内容已保留。',
    en: 'The sync position is invalid. Local content is kept.',
  },
  errorProtocol: {
    'zh-CN': '服务器协议不兼容，请升级客户端。',
    en: 'The server protocol is incompatible. Update the client.',
  },
  errorInvalid: {
    'zh-CN': '请求参数无效，请检查后重试。',
    en: 'Invalid request. Check your input and try again.',
  },
  errorStorage: { 'zh-CN': '本机存储操作失败。', en: 'A local storage operation failed.' },
  storageBusy: { 'zh-CN': '本机存储正忙。', en: 'Local storage is busy.' },
  storageFull: { 'zh-CN': '磁盘空间不足。', en: 'The disk is full.' },
  storagePermission: {
    'zh-CN': '本机存储权限不足或位置只读。',
    en: 'Access was denied or the storage location is read-only.',
  },
  storageCorrupt: {
    'zh-CN': '本机数据库损坏或格式无法识别。请保留原始文件。',
    en: 'The local database is damaged or unrecognized. Keep the original files.',
  },
  storageIo: { 'zh-CN': '本机文件读写失败。', en: 'Could not read or write a local file.' },
  storageDatabase: { 'zh-CN': '本机数据库操作失败。', en: 'A local database operation failed.' },
  storageOwnership: {
    'zh-CN': '数据库归属与登记的空间不符，已停止访问。请保留原始文件。',
    en: 'The database does not match the registered space. Access stopped. Keep the original files.',
  },
  storageRecovery: {
    'zh-CN': '本机存储需要恢复。请保留原始文件和相关目录。',
    en: 'Local storage needs recovery. Keep the original files and folders.',
  },
  errorSchema: {
    'zh-CN': '本机数据版本较新，请升级客户端后再打开。',
    en: 'Local data uses a newer schema. Update the client before opening it.',
  },
  errorMissing: {
    'zh-CN': '笔记或空间不存在。',
    en: 'The note or space was not found.',
  },
  errorNetwork: {
    'zh-CN': '无法连接服务器。本机内容保留，联网后可重试。',
    en: 'Could not reach the server. Local content is kept; retry when connected.',
  },
  errorBusy: {
    'zh-CN': '服务器暂时不可用，请稍后重试。',
    en: 'The server is temporarily unavailable. Try again later.',
  },
  errorLarge: {
    'zh-CN': '笔记超过大小限制，请缩短内容后重试。',
    en: 'This note exceeds the size limit. Shorten it and try again.',
  },
  errorGeneration: {
    'zh-CN': '本机版本已变化，请另存副本以保留当前输入。',
    en: 'The local version changed. Save a copy to keep your input.',
  },
  errorSession: {
    'zh-CN': '当前账号或空间已变化，请重试。',
    en: 'The active account or space changed. Try again.',
  },
  errorExport: {
    'zh-CN': '导出未完成，请检查磁盘空间与所选目录权限。',
    en: 'Export did not finish. Check disk space and directory permissions.',
  },
  errorFileExists: {
    'zh-CN': '目标文件已存在，请使用新的文件名；已有文件未改动。',
    en: 'The destination exists. Choose a new file name. The existing file was not changed.',
  },
  errorPermission: {
    'zh-CN': '没有权限写入所选目录，请重新选择。',
    en: 'The selected directory is not writable. Choose another directory.',
  },
  errorLocalPath: {
    'zh-CN': '请选择有效的本地导出目录。',
    en: 'Choose a valid local export directory.',
  },
  errorBrowser: {
    'zh-CN': '无法打开系统浏览器。',
    en: 'Could not open the system browser.',
  },
  errorLink: {
    'zh-CN': '仅允许打开 HTTP 或 HTTPS 链接。',
    en: 'Only HTTP and HTTPS links can be opened.',
  },
  errorWindow: {
    'zh-CN': '窗口操作未完成，请重试。',
    en: 'The window operation did not finish. Try again.',
  },
  errorDeleted: {
    'zh-CN': '回收站笔记需先恢复才能编辑。',
    en: 'Restore this note from trash before editing.',
  },
  globalSearch: {
    'zh-CN': '全局搜索',
    en: 'Global search',
  },
  searchTruncated: {
    'zh-CN': '仅显示前 50 条，请细化关键词',
    en: 'Showing the first 50 results — refine your query',
  },
  searchNoResults: {
    'zh-CN': '无匹配',
    en: 'No matches',
  },
  searchEmptyQuery: {
    'zh-CN': '输入关键词搜索',
    en: 'Type a query to search',
  },
  searchFailed: {
    'zh-CN': '搜索失败，请重试。',
    en: 'Search failed. Try again.',
  },
  searchLoading: {
    'zh-CN': '搜索中…',
    en: 'Searching…',
  },
  searchScopeHintLocal: {
    'zh-CN': '仅搜索本机内容与回收站',
    en: 'Searches only local content and trash',
  },
  searchScopeHintAccount: {
    'zh-CN': '仅搜索本机内容，含当前账号本地副本与回收站',
    en: 'Searches only local content, including the current account\u2019s local copy and trash',
  },
  closeWindow: {
    'zh-CN': '关闭窗口',
    en: 'Close window',
  },
  welcomeStatus: {
    'zh-CN': '空白页',
    en: 'Welcome screen',
  },
  findWord: { 'zh-CN': '全字匹配', en: 'Match whole word' },
  findRegex: { 'zh-CN': '使用正则表达式', en: 'Regular expression' },
  invalidPattern: { 'zh-CN': '正则表达式无效', en: 'Invalid regular expression' },
  toggleReplace: { 'zh-CN': '展开或收起替换', en: 'Toggle replace' },
  replacePlaceholder: { 'zh-CN': '替换为', en: 'Replace with' },
  replaceOne: { 'zh-CN': '替换', en: 'Replace' },
  replaceEvery: { 'zh-CN': '全部替换', en: 'Replace all' },
  replaceTooLong: {
    'zh-CN': '替换后超过 1 MiB，正文未变更。',
    en: 'Replacement exceeds 1 MiB. No changes made.',
  },
  findPlaceholder: {
    'zh-CN': '查找文字',
    en: 'Find text',
  },
  findCount: {
    'zh-CN': '第 {current} / 共 {total}',
    en: '{current} / {total}',
  },
  findNext: {
    'zh-CN': '下一个',
    en: 'Next',
  },
  findPrev: {
    'zh-CN': '上一个',
    en: 'Previous',
  },
  findClose: {
    'zh-CN': '关闭查找',
    en: 'Close find',
  },
  findCaseSensitive: {
    'zh-CN': '区分大小写',
    en: 'Match case',
  },
} as const;
export type MessageKey = keyof typeof messages;
export type MessageArgs = Record<string, string | number>;
export interface Message {
  key: MessageKey;
  args?: MessageArgs;
}
export type Translator = (key: MessageKey, args?: MessageArgs) => string;
export type CountMessageKey = {
  [Key in MessageKey]: (typeof messages)[Key]['en'] extends `${string}{count}${string}`
    ? Key
    : never;
}[MessageKey];
// Every count-bearing English message must explicitly define its singular form.
// Keep the plural catalogue as the default, including zero and nonnumeric display values.
export const englishSingularMessages = {
  dropImageCount: 'Drop to insert {count} image',
  selectedCount: '{count} selected',
  batchResult: '{count} moved to trash · {failed} failed',
  undoResult: '{count} restored · {failed} failed',
  batchPurgedLocal: 'Permanently deleted {count} note',
  batchPurgedLocalFailed: 'Permanently deleted {count} note · {failed} failed',
  purgeConfirmBatch: 'Permanently delete {count} note?',
  pending: 'Pending · {count}',
  imported: 'Copied {count} note. The original remains in the source space.',
  records: '{count} note',
  matches: '{count} match',
  characters: '{count} character',
  noteCountSuffix: ' ({count} note)',
  importCount: 'Copy {count} local note to',
  importSubmit: 'Import {count} local note',
  leaveImagesHelp:
    '{count} image has no confirmed cloud copy. Export notes including Trash, or continue and keep the image on this device.',
} as const satisfies Record<CountMessageKey, string>;
const englishPluralRules = new Intl.PluralRules('en');
export function createTranslator(language: Language): Translator {
  return (key, args = {}) => {
    if (key === 'shareDays' && language === 'en' && Number(args.days) === 1) return '1 day';
    const template =
      language === 'en' &&
      Object.hasOwn(englishSingularMessages, key) &&
      args.count !== undefined &&
      englishPluralRules.select(Number(args.count)) === 'one'
        ? englishSingularMessages[key as CountMessageKey]
        : messages[key][language];
    return template.replace(/\{(\w+)\}/g, (match, name: string) => String(args[name] ?? match));
  };
}
export class LocalizedError extends Error {
  constructor(public readonly key: MessageKey) {
    super(key);
  }
}
