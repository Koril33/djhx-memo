<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '../../desktop/src/Icon.svelte';
  import brandIcon from '../../assets/brand/png/icon-128.png';
  import { brandNames } from '../../desktop/src/lib/brand';
  import { SectionAnchors, SectionNavigation } from '../../desktop/src/lib/section-navigation';
  import { createTranslator } from '../../desktop/src/lib/i18n';
  import {
    defaultPreferences,
    formatTime,
    loadPreferences,
    resolveLanguage,
    resolveTheme,
    savePreferences,
    type Preferences,
  } from '../../desktop/src/lib/preferences';
  import {
    ApiError,
    attachmentLimits,
    downloadExport,
    forgetSession,
    getImage,
    getNote,
    inspectSession,
    listNotes,
    login,
    logout,
    newerRevision,
    purgeNote,
    putImage,
    register,
    saveNote,
    session,
    setDeleted,
    status,
    subscribe,
    type Note,
    type Session,
  } from './api';
  import { drafts, type Draft } from './model';
  import { operations, type PendingOp } from './operations';
  import {
    imageBlock,
    prepareBrowserImage,
    withinImageLimit,
    type ImageInput,
  } from './browser-images';
  import { MAX_IMAGE_BATCH } from '../../desktop/src/lib/image-drop';
  import NotebookEditor from './NotebookEditor.svelte';
  import Settings from './Settings.svelte';
  import { webCopy } from './web-copy';
  import './app.css';

  type Summary = Awaited<ReturnType<typeof listNotes>>['notes'][number];
  type Tab = 'account' | 'devices' | 'appearance' | 'editor' | 'share';
  type Change = 'delete' | 'restore' | 'purge';
  type Frozen = { opId: string; content: string };
  type Document = {
    key: number;
    id: string;
    rev: string;
    content: string;
    confirmed: string;
    note: Note | null;
    frozen?: Frozen;
    compositionBase?: string;
    moveDraftFrom?: string;
    recovery?: { id: string; original?: Draft };
    rejected?: { content: string; message: string };
    conflict?: boolean;
  };

  let preferences = { ...defaultPreferences };
  let systemLanguage = navigator.language;
  const themeQuery = matchMedia('(prefers-color-scheme: dark)');
  let systemDark = themeQuery.matches;
  let profile: Session | null = null;
  let authLoading = true;
  let authBusy = false;
  let registerMode = false;
  let username = '';
  let password = '';
  let invite = '';
  let deviceName = 'DJHX MEMO Web';
  let authError = '';
  let capabilities: string[] = [];
  let uploadLimit: Awaited<ReturnType<typeof attachmentLimits>> | null = null;
  const initialPath = location.pathname;
  const openOnLoad = /^\/app\/notes\/([a-f0-9-]{36})$/.exec(initialPath)?.[1];
  let deepLink = openOnLoad;
  let section: 'notes' | 'trash' =
    initialPath === '/app/trash' || new URLSearchParams(location.search).get('view') === 'trash'
      ? 'trash'
      : 'notes';
  let searchScope: 'current' | 'all' = 'current';
  let query = '';
  let notes: Summary[] = [];
  let nextCursor: string | null = null;
  let listBusy = false;
  let listError = '';
  let noteResults: HTMLElement;
  let sectionWaiting = false;
  let sectionError = '';
  let navigationSerial = 0;
  const anchors = new SectionAnchors();
  const sections = new SectionNavigation((visible) => (sectionWaiting = visible));

  function cancelSection(): void {
    sections.cancel();
    sectionError = '';
  }
  let selected = new Set<string>();
  let multi = false;
  let pageAbort: AbortController | undefined;
  let noteAbort: AbortController | undefined;
  let searchTimer: ReturnType<typeof setTimeout>;
  let documentTimer: ReturnType<typeof setTimeout>;
  let maxTimer: ReturnType<typeof setTimeout>;
  let undoTimer: ReturnType<typeof setTimeout>;
  let timerOn = false;
  let noteOpening = false;
  let doc: Document | null = null;
  let docKey = 0;
  let editor: NotebookEditor;
  type Position = NonNullable<ReturnType<NotebookEditor['capturePosition']>>;
  const positions = new Map<string, { rev: string; position: Position }>();

  function rememberPosition(position = editor?.capturePosition()): void {
    if (
      !position ||
      !doc ||
      doc.rev === '0' ||
      doc.note?.deleted ||
      needsRecovery ||
      doc.content !== doc.confirmed
    )
      return;
    positions.delete(doc.id);
    positions.set(doc.id, { rev: doc.rev, position });
    if (positions.size > 3) positions.delete(positions.keys().next().value!);
  }

  function savedPosition(target: Document): Position | undefined {
    const saved = positions.get(target.id);
    if (
      !needsRecovery &&
      !query.trim() &&
      !target.note?.deleted &&
      target.content === target.confirmed &&
      saved?.rev === target.rev
    )
      return saved.position;
  }

  async function returnToList(): Promise<void> {
    const target = doc;
    const content = target?.content;
    const id = target?.id;
    const position = editor?.capturePosition();
    mobileEditor = false;
    if ((await flush()) && target === doc && doc?.id === id && doc?.content === content && position)
      rememberPosition(position);
  }

  let composing = false;
  let editSerial = 0;
  let saving = false;
  let saveError = '';
  let storageError = '';
  let saveInFlight: Promise<boolean> | null = null;
  let savingDocument: Document | null = null;
  let sendImageBusy = false;
  let imageSerial = 0;
  let statusBusy = false;
  let eventStream: AbortController | undefined;
  let eventRetry: ReturnType<typeof setTimeout>;
  let sessionNotices: BroadcastChannel | undefined;
  let needsRecovery = false;
  let online = navigator.onLine;
  let lastChecked: string | null = null;
  let lastHead: string | null = null;
  let notice = '';
  let actionError = '';
  let actionBusy = false;
  let mobileEditor = false;
  let importInput: HTMLInputElement;
  let searchInput: HTMLInputElement;
  let settings: { tab: Tab; noteId: string | null;
    snapshot?: { key:number; serial:number; source:string; title:string; unsaved:boolean; prepare: ReturnType<typeof webCopy>; }
  } | null = null;
  $: if (settings?.snapshot && (doc?.key !== settings.snapshot.key || doc?.id !== settings.noteId ||
    doc?.note?.deleted || needsRecovery || deletingIds.has(doc.id))) {
    settings = null;
    shareAnchor = null;
  }
  let purgeDialog: HTMLDialogElement;
  let cancelPurge: HTMLButtonElement;
  let purgeTargets: Summary[] = [];
  let undoActions: { note: Summary; deleted: boolean }[] = [];
  let recoveryDrafts: Draft[] = [];
  let showDrafts = false;
  let syncDetails = false;
  let shareAnchor: { id: string; rev: string } | null = null;
  const pendingChanges = new Map<string, PendingOp>();
  let deletingIds = new Set<string>();
  // Svelte must observe a new Set for the editor and preview to become
  // read-only before the first asynchronous read or write for this note.
  function lockNote(id: string): boolean {
    if (deletingIds.has(id) || (doc?.id === id && (composing || saving || isDirty))) return false;
    deletingIds = new Set(deletingIds).add(id);
    return true;
  }

  function unlockNote(active: Session, id: string): void {
    if (profile !== active) return;
    deletingIds.delete(id);
    deletingIds = new Set(deletingIds);
  }

  $: language = resolveLanguage(preferences.language, systemLanguage);
  $: t = createTranslator(language);
  let publicName = '';
  let publicIcon = brandIcon;
  $: mark = publicName || brandNames[language];
  $: theme = resolveTheme(preferences.theme, systemDark);
  $: document.documentElement.dataset.theme = theme;
  $: document.documentElement.lang = language;
  $: document.title = mark;
  $: allowImages = capabilities.includes('attachments_v1');
  $: allowShare = capabilities.includes('note_share_v1');
  $: manageShare = allowShare || capabilities.includes('note_share_manage_v1');
  $: menuNote = doc?.id;
  $: if (menuNote || !profile) closePopovers();
  $: labels = new Map(notes.map((item) => [item.id, item.title]));
  $: isDirty = !!doc && (doc.content !== doc.confirmed || !!doc.frozen);
  $: currentTitle = doc ? titleFrom(doc.content) : '';
  $: selectedNotes = notes.filter((note) => selected.has(note.id));

  function words(zh: string, en: string): string {
    return language === 'zh-CN' ? zh : en;
  }

  function errorText(error: unknown): string {
    const code = error instanceof ApiError ? error.code : '';
    switch (code) {
      case 'AUTH_REQUIRED':
        return t('authRequired');
      case 'AUTH_INVALID_CREDENTIALS':
        return words('用户名或密码不正确。', 'The username or password is incorrect.');
      case 'INVITE_INVALID':
        return words('邀请码无效或已使用。', 'The invitation code is invalid or already used.');
      case 'USERNAME_TAKEN':
        return words('此用户名已被使用。', 'That username is already in use.');
      case 'RATE_LIMITED':
        return words('请求过于频繁，请稍后重试。', 'Too many requests. Try again shortly.');
      case 'NOTE_TOO_LARGE':
      case 'PAYLOAD_TOO_LARGE':
        return words('笔记超出允许的大小。', 'The note exceeds the size limit.');
      case 'SYNC_EPOCH_MISMATCH':
        return words(
          '服务器数据已恢复，请保全未提交的正文后重新登录。',
          'The server was restored. Preserve your unsaved text and sign in again.',
        );
      case 'SHARE_STATE_CHANGED':
        return t('shareChanged');
      case 'SHARE_LIMIT_REACHED':
        return t('shareLimit');
      case 'NOTE_PURGED':
        return t('notePurged');
      case 'WEB_NOTE_CHANGED':
      case 'PURGE_CONFLICT':
        return words(
          '笔记已变化，操作未执行。请刷新并核对后再试。',
          'The note changed. No action was taken. Refresh and review it before retrying.',
        );
      case 'ATTACHMENTS_DISABLED':
        return words('此实例暂停图片上传。', 'This server has paused image uploads.');
      case 'ATTACHMENT_QUOTA_EXCEEDED':
        return words('账号图片空间已满。', 'Your account image storage is full.');
      case 'INVALID_REQUEST':
        return words(
          '服务器拒绝了此操作，请核对输入后重试。',
          'The server rejected this action. Check the input and try again.',
        );
      case 'NOT_FOUND':
        return words('此项目已不可用，请刷新。', 'This item is unavailable. Refresh the list.');
      default:
        return navigator.onLine
          ? words('操作未完成，请重试。', 'The action did not complete. Try again.')
          : words('网络连接已断开。', 'You are offline.');
    }
  }

  function handleError(error: unknown): string {
    const code = error instanceof ApiError ? error.code : '';
    if (code === 'AUTH_REQUIRED' || code === 'WEB_SESSION_CHANGED') {
      const previous = profile;
      if (previous && doc && !composing) void storeDraft(doc, previous);
      forgetSession();
      endSession(t('authRequired'));
      if (previous)
        void inspectSession()
          .then((current) => {
            if (
              !profile &&
              !authBusy &&
              current.user_id === previous.user_id &&
              current.device_id === previous.device_id &&
              current.epoch !== previous.epoch
            ) {
              authError = errorText(new ApiError('SYNC_EPOCH_MISMATCH', 409));
            }
          })
          .catch(() => {});
    } else if (code === 'SYNC_EPOCH_MISMATCH') needsRecovery = true;
    return errorText(error);
  }

  function titleFrom(source: string): string {
    const first =
      source
        .split('\n')
        .find((line) => line.trim())
        ?.trim() ?? '';
    return (
      Array.from(first.replace(/^#{1,6}\s+/, ''))
        .slice(0, 80)
        .join('') || t('emptyNoteTitle')
    );
  }

  function conflictTitle(conflict: Note['conflict']): string {
    if (!conflict) return t('conflictHelp');
    const device = conflict.source_device_name || conflict.source_device_id;
    return device
      ? `${t('conflictHelp')} · ${device} · ${time(conflict.detected_at)}`
      : `${t('conflictHelp')} · ${time(conflict.detected_at)}`;
  }

  function time(value: string | null): string {
    return formatTime(value, language, preferences.timeZone, t('noRecord'));
  }

  function preference<K extends keyof Preferences>(key: K, value: Preferences[K]): void {
    preferences = { ...preferences, [key]: value };
    try {
      savePreferences(localStorage, preferences);
    } catch {
      /* Preferences remain active in this tab. */
    }
  }

  function endSession(message = ''): void {
    cancelSection();
    anchors.clear();
    clearTimeout(searchTimer);
    if (profile) username = profile.username;
    positions.clear();
    profile = null;
    clearTimeout(eventRetry);
    eventStream?.abort();
    eventStream = undefined;
    statusBusy = false;
    actionBusy = false;
    sendImageBusy = false;
    pageAbort?.abort();
    noteAbort?.abort();
    stopTimers();
    doc = null;
    saving = false;
    saveInFlight = null;
    savingDocument = null;
    settings = null;
    capabilities = [];
    uploadLimit = null;
    notes = [];
    listError = '';
    nextCursor = null;
    selected = new Set();
    multi = false;
    undoActions = [];
    query = '';
    recoveryDrafts = [];
    showDrafts = false;
    syncDetails = false;
    composing = false;
    mobileEditor = false;
    needsRecovery = false;
    lastHead = null;
    lastChecked = null;
    saveError = '';
    actionError = '';
    notice = '';
    storageError = '';
    shareAnchor = null;
    deletingIds = new Set();
    pendingChanges.clear();
    authError = message;
  }

  function getDeviceId(user: string): string {
    const key = `djhx-web.device.${user.toLowerCase()}`;
    try {
      const existing = localStorage.getItem(key);
      if (existing) return existing;
      const id = crypto.randomUUID();
      localStorage.setItem(key, id);
      return id;
    } catch {
      return crypto.randomUUID();
    }
  }

  async function enterSession(next: Session): Promise<void> {
    endSession();
    profile = next;
    authError = '';
    void refreshList();
    void refreshStatus();
    connectEvents(next);
    await readDrafts(next);
    await reconcileOperations(next);
    if (profile === next && deepLink) {
      const target = deepLink;
      deepLink = undefined;
      void openNote({ id: target });
    }
  }

  function connectEvents(active: Session, wait = 1000): void {
    if (profile !== active || eventStream) return;
    const controller = new AbortController();
    eventStream = controller;
    let nextDelay = wait;
    void subscribe((event) => {
      if (profile !== active || controller.signal.aborted) return;
      nextDelay = 1000;
      if (event.epoch !== active.epoch) {
        needsRecovery = true;
        controller.abort();
      } else if (lastHead !== event.head_seq) {
        void refreshStatus();
      }
    }, controller.signal)
      .catch((error: unknown) => {
        if (
          profile === active &&
          !controller.signal.aborted &&
          error instanceof ApiError &&
          error.status === 401
        ) {
          handleError(error);
        }
      })
      .finally(() => {
        if (eventStream === controller) eventStream = undefined;
        if (profile === active && !controller.signal.aborted) {
          eventRetry = setTimeout(
            () => connectEvents(active, Math.min(nextDelay * 2, 30_000)),
            nextDelay,
          );
        }
      });
  }

  async function checkSession(): Promise<void> {
    authLoading = true;
    try {
      await enterSession(await session());
    } catch (error) {
      if (!(error instanceof ApiError && error.code === 'AUTH_REQUIRED'))
        authError = errorText(error);
    } finally {
      authLoading = false;
    }
  }

  async function authenticate(): Promise<void> {
    if (authBusy) return;
    authBusy = true;
    authError = '';
    try {
      const data = {
        username: username.trim(),
        password,
        device_id: getDeviceId(username.trim()),
        device_name: deviceName.trim() || 'DJHX MEMO Web',
      };
      const next = registerMode
        ? await register({ ...data, invite_code: invite.trim() })
        : await login(data);
      password = '';
      invite = '';
      sessionNotices?.postMessage('changed');
      await enterSession(next);
    } catch (error) {
      authError = errorText(error);
    } finally {
      authBusy = false;
    }
  }

  async function signOut(): Promise<void> {
    const active = profile;
    if (!active) return;
    if (
      !(await flush()) &&
      !confirm(
        words(
          '有内容尚未提交。仍要退出并保留可恢复的浏览器草稿？',
          'Some text has not been saved. Sign out and keep the recoverable browser draft?',
        ),
      )
    )
      return;
    if (profile !== active) return;
    try {
      await logout();
      if (profile !== active) return;
      sessionNotices?.postMessage('changed');
      endSession();
    } catch (error) {
      // A delayed result for a superseded session must never clear the new one.
      if (profile === active) {
        actionError = handleError(error);
        settings = null;
      }
    }
  }

  function pendingChange(id: string): boolean {
    return deletingIds.has(id) || Array.from(pendingChanges.values()).some((op) => op.id === id);
  }

  function canRefresh(target: Document): boolean {
    return (
      !needsRecovery &&
      !noteOpening &&
      !composing &&
      !saving &&
      !pendingChange(target.id) &&
      !target.frozen &&
      target.content === target.confirmed
    );
  }

  function sessionFailure(error: unknown): boolean {
    return (
      error instanceof ApiError &&
      (error.code === 'AUTH_REQUIRED' || error.code === 'WEB_SESSION_CHANGED')
    );
  }

  async function refreshStatus(manual = false, forShare = false): Promise<void> {
    const active = profile;
    if (!active || statusBusy) return;
    statusBusy = true;
    try {
      const current = await status();
      if (profile !== active) return;
      if (current.epoch !== active.epoch) {
        needsRecovery = true;
        return;
      }
      const changed = lastHead !== null && lastHead !== current.head_seq;
      lastHead = current.head_seq;
      capabilities = current.capabilities ?? [];
      lastChecked = new Date().toISOString();
      if (!capabilities.includes('attachments_v1')) uploadLimit = null;
      else if (!uploadLimit || manual) {
        void attachmentLimits(active.epoch)
          .then((limits) => {
            if (profile === active) uploadLimit = limits;
          })
          .catch(() => {});
      }
      if (changed || manual) {
        void refreshList();
        const opened = doc;
        if (opened && opened.rev !== '0' && canRefresh(opened)) {
          // A save (including a conflict) can mutate this same object in
          // place and leave it clean again before the old read completes.
          const { id, rev } = opened;
          const serial = editSerial;
          const stillCurrent = () =>
            profile === active &&
            doc === opened &&
            opened.id === id &&
            opened.rev === rev &&
            editSerial === serial &&
            canRefresh(opened);
          try {
            const next = await getNote(id);
            if (stillCurrent() && next.id === id && newerRevision(next.rev, rev)) {
              doc = {
                ...opened,
                rev: next.rev,
                note: next,
                content: next.content,
                confirmed: next.content,
              };
            }
          } catch (error) {
            if (sessionFailure(error)) throw error;
            if (stillCurrent() && error instanceof ApiError && error.code === 'NOT_FOUND') {
              doc = null;
              mobileEditor = false;
              notice = t('notePurged');
            }
          }
        }
      }
    } catch (error) {
      if (forShare) throw error;
      if (profile === active && (manual || error instanceof ApiError))
        actionError = handleError(error);
    } finally {
      if (profile === active) statusBusy = false;
    }
  }

  function refreshList(append = false): Promise<void> {
    const active = profile;
    if (!active || (append && (!nextCursor || listBusy))) return Promise.resolve();
    pageAbort?.abort();
    const controller = new AbortController();
    pageAbort = controller;
    listBusy = true;
    listError = '';
    const cursor = append ? (nextCursor ?? undefined) : undefined;
    const term = query.trim();
    const deleted = term && searchScope === 'all' ? 'all' : section === 'trash';
    return listNotes({ query: term || undefined, deleted, cursor, limit: 45 }, controller.signal)
      .then((page) => {
        if (profile !== active || controller.signal.aborted) return;
        const rows = new Map((append ? notes : []).map((note) => [note.id, note]));
        for (const note of page.notes) rows.set(note.id, note);
        notes = Array.from(rows.values());
        nextCursor = page.next_cursor;
      })
      .catch((error) => {
        if (profile === active && !controller.signal.aborted) listError = handleError(error);
      })
      .finally(() => {
        if (pageAbort === controller) listBusy = false;
      });
  }

  function search(): void {
    cancelSection();
    clearTimeout(searchTimer);
    selected = new Set();
    pageAbort?.abort();
    notes = [];
    nextCursor = null;
    listBusy = true;
    searchTimer = setTimeout(() => void refreshList(), 170);
  }

  function navigateResults(event: KeyboardEvent, index = -1): void {
    if (event.isComposing || event.keyCode === 229 || multi || !query.trim() || !notes.length)
      return;
    if (index === -1 && event.key === 'Enter') {
      event.preventDefault();
      void openNote(notes[0]);
      return;
    }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    const next = index + (event.key === 'ArrowDown' ? 1 : -1);
    if (next < 0) searchInput?.focus();
    else
      resultList
        ?.querySelectorAll<HTMLButtonElement>('.note-row')
        [Math.min(next, notes.length - 1)]?.focus();
  }

  let resultList: HTMLUListElement;
  async function changeSection(): Promise<void> {
    if (sections.active) {
      cancelSection();
      return;
    }
    const active = profile;
    if (!active || actionBusy || sendImageBusy || needsRecovery) return;
    navigationSerial++;
    sectionError = '';
    noteAbort?.abort();
    noteAbort = undefined;
    noteOpening = false;
    const from = section;
    const target = from === 'notes' ? 'trash' : 'notes';
    const opened = doc?.key;
    await sections.start(async (signal) => {
      const current = () => !signal.aborted && profile === active && section === from &&
        doc?.key === opened && !actionBusy && !sendImageBusy && !needsRecovery;
      if (!(await flush()) || !current()) return;
      const head = lastHead;
      const page = await listNotes({ deleted: target === 'trash', limit: 45 }, signal);
      // The old note remains editable throughout the network round trip.
      if (!current() || !(await flush()) || !current() || composing || doc?.frozen ||
          (doc && doc.confirmed !== doc.content && (doc.rev !== '0' || doc.content.trim()))) return;
      rememberPosition();
      anchors.capture(noteResults, from === 'trash', query);
      const url = new URL(location.href);
      url.pathname = '/app/';
      if (target === 'trash') url.searchParams.set('view', 'trash');
      else url.searchParams.delete('view');
      history.replaceState(null, '', `${url.pathname}${url.search}`);
      clearTimeout(searchTimer);
      pageAbort?.abort();
      pageAbort = undefined;
      listBusy = false;
      listError = '';
      section = target;
      doc = null;
      mobileEditor = false;
      query = '';
      searchScope = 'current';
      selected = new Set();
      multi = false;
      notes = page.notes;
      nextCursor = page.next_cursor;
      await tick();
      if (signal.aborted || profile !== active || section !== target) return;
      anchors.restore(noteResults, target === 'trash');
      if (head !== lastHead) void refreshList();
    }, (error) => {
      if (profile !== active) return;
      const message = handleError(error);
      if (profile === active) sectionError = message;
    });
  }

  async function openNote(note: Pick<Summary, 'id'>): Promise<void> {
    cancelSection();
    const intent = ++navigationSerial;
    const active = profile;
    if (!active || !(await flush()) || profile !== active || intent !== navigationSerial) return;
    noteAbort?.abort();
    rememberPosition();
    const controller = new AbortController();
    noteAbort = controller;
    noteOpening = true;
    actionError = '';
    saveError = '';
    mobileEditor = true;
    try {
      const next = await getNote(note.id, controller.signal);
      if (profile !== active || controller.signal.aborted) return;
      doc = {
        key: ++docKey,
        id: next.id,
        rev: next.rev,
        note: next,
        content: next.content,
        confirmed: next.content,
      };
      noteOpening = false;
      await tick();
      if (profile !== active || controller.signal.aborted || doc?.id !== next.id) return;
      if (query.trim()) await editor?.findTerm(query.trim());
    } catch (error) {
      if (!controller.signal.aborted && profile === active) actionError = handleError(error);
    } finally {
      if (noteAbort === controller) noteOpening = false;
    }
  }

  async function newNote(content = '', recovery?: Document['recovery']): Promise<void> {
    cancelSection();
    const intent = ++navigationSerial;
    const active = profile;
    if (!active || !(await flush()) || profile !== active || intent !== navigationSerial) return;
    rememberPosition();
    noteAbort?.abort();
    noteOpening = false;
    actionError = '';
    saveError = '';
    doc = {
      key: ++docKey,
      id: crypto.randomUUID(),
      rev: '0',
      note: null,
      content: '',
      confirmed: '',
      recovery,
    };
    mobileEditor = true;
    if (content) edit(content);
    await tick();
    await editor?.focusEditor();
  }

  async function closeNote(): Promise<void> {
    cancelSection();
    const intent = ++navigationSerial;
    if (!(await flush()) || intent !== navigationSerial) return;
    rememberPosition();
    noteAbort?.abort();
    doc = null;
    noteOpening = false;
    mobileEditor = false;
    selected = new Set();
  }

  function stopTimers(): void {
    clearTimeout(documentTimer);
    clearTimeout(maxTimer);
    timerOn = false;
  }

  function scheduleSave(): void {
    if (composing) return;
    clearTimeout(documentTimer);
    documentTimer = setTimeout(() => void flush(), 300);
    if (!timerOn) {
      timerOn = true;
      maxTimer = setTimeout(() => void flush(), 1000);
    }
  }

  function edit(content: string): void {
    if (!doc || doc.note?.deleted || needsRecovery || deletingIds.has(doc.id)) return;
    editSerial++;
    doc.content = content.replace(/\r\n?/g, '\n');
    doc = doc;
    if (!composing) commitInput(doc);
  }

  function commitInput(target: Document): void {
    saveError = target.rejected?.content === target.content ? target.rejected.message : '';
    void storeDraft(target);
    if (saveError) stopTimers();
    else scheduleSave();
  }

  function composition(active: boolean): void {
    composing = active;
    if (active) {
      editSerial++;
      if (doc) doc.compositionBase ??= doc.content;
      stopTimers();
    } else if (doc) {
      doc.compositionBase = undefined;
      commitInput(doc);
    }
  }

  async function storeDraft(target: Document, account = profile): Promise<void> {
    if (!account) return;
    // An older save can settle mid-composition. Only the text preceding
    // composition is eligible for recovery until the final input event.
    const content = target.compositionBase ?? target.content;
    const fromId = target.moveDraftFrom;
    const clear =
      !target.frozen && (content === target.confirmed || (target.rev === '0' && !content.trim()));
    try {
      await drafts.update(
        account.user_id,
        {
          id: target.id,
          baseRev: target.rev,
          content,
          epoch: account.epoch,
          opId: target.frozen?.opId,
          frozenContent: target.frozen?.content,
          sessionTag: account.session_tag,
        },
        { fromId, clear },
      );
      if (target.moveDraftFrom === fromId) target.moveDraftFrom = undefined;
      if (profile === account && doc === target) storageError = '';
    } catch {
      if (profile === account && doc === target)
        storageError = words(
          '浏览器无法保存恢复草稿，请复制或下载正文。',
          'The browser could not keep a recovery draft. Copy or download your text.',
        );
    }
  }

  async function drain(target: Document, active: Session): Promise<boolean> {
    while (
      profile === active &&
      doc === target &&
      !composing &&
      !needsRecovery &&
      (target.content !== target.confirmed || target.frozen)
    ) {
      if (target.rev === '0' && !target.content.trim() && !target.frozen) return true;
      // A later operation can be awaiting confirmation even after undo
      // brings the editor back to the text rejected by the previous one.
      target.rejected = undefined;
      target.frozen ??= { opId: crypto.randomUUID(), content: target.content };
      const frozen = target.frozen;
      const sourceId = target.id;
      await storeDraft(target, active);
      if (profile !== active || doc !== target) return false;
      try {
        const result = await saveNote({
          id: target.id,
          baseRev: target.rev,
          epoch: active.epoch,
          opId: frozen.opId,
          content: frozen.content,
        });
        if (profile !== active || doc !== target) return false;
        const conflict = result.status === 'conflict';
        const id = conflict ? result.conflict_note_id : result.note_id;
        const rev = conflict ? result.conflict_rev : result.rev;
        if (!id || !rev || result.error) {
          saveError =
            result.error?.code === 'NOTE_PURGED'
              ? t('notePurged')
              : words(
                  '服务器未接受保存，请重试或另存为新笔记。',
                  'The server did not accept the save. Retry or save a new note.',
                );
          return false;
        }
        // Follow only this editor's own successful save of the exact snapshot.
        // A pull, conflict redirect or unrelated edit requires a new decision.
        const snapshot = settings?.snapshot;
        if (!conflict && snapshot?.unsaved && settings?.noteId === id &&
          snapshot.key === target.key && snapshot.serial === editSerial &&
          snapshot.source === frozen.content && target.content === frozen.content) {
          shareAnchor = {id, rev};
          snapshot.unsaved = false;
          settings = settings;
        }
        target.id = id;
        target.rev = rev;
        target.confirmed = frozen.content;
        target.frozen = undefined;
        target.rejected = undefined;
        target.conflict = target.conflict || conflict;
        if (target.note && !conflict)
          target.note = { ...target.note, rev, content: frozen.content };
        if (conflict) {
          target.moveDraftFrom ??= sourceId;
          target.note = null;
          notice = t('conflictOpened');
        }
        saveError = '';
        doc = target;
        await storeDraft(target, active);
        if (profile !== active || doc !== target) return false;
        if (target.recovery && !target.moveDraftFrom) {
          const recovered = target.recovery;
          await removeRecovery(active, recovered.id, recovered.original);
          if (profile !== active || doc !== target) return false;
          target.recovery = undefined;
        }
        void refreshList();
      } catch (error) {
        if (profile === active && doc === target) {
          const message = handleError(error);
          if (profile !== active || doc !== target) return false;
          saveError = message;
          if (error instanceof ApiError && !error.retryable) {
            // Only the frozen text was refused. A later edit may already
            // have consumed its debounce timer while this request was pending.
            target.frozen = undefined;
            target.rejected = { content: frozen.content, message };
            void storeDraft(target, active);
            if (!composing && !needsRecovery && target.content !== frozen.content) {
              saveError = '';
              continue;
            }
          }
        }
        return false;
      }
    }
    return profile === active && doc === target && !composing && !needsRecovery;
  }

  function flush(): Promise<boolean> {
    stopTimers();
    if (!doc || !profile) return Promise.resolve(true);
    // Even an unchanged buffer may still be finishing an IME session. Keep
    // its editor mounted until the deferred composition end has run.
    if (composing) return Promise.resolve(false);
    if (doc.content === doc.confirmed && !doc.frozen) return Promise.resolve(true);
    if (doc.rejected?.content === doc.content || needsRecovery) return Promise.resolve(false);
    if (savingDocument === doc && saveInFlight) return saveInFlight;
    const target = doc;
    saving = true;
    savingDocument = target;
    const work = drain(target, profile).finally(() => {
      if (savingDocument === target) {
        saving = false;
        savingDocument = null;
        saveInFlight = null;
      }
    });
    saveInFlight = work;
    return work;
  }

  async function readDrafts(account: Session): Promise<void> {
    try {
      const result = await drafts.list(account.user_id);
      if (profile === account) recoveryDrafts = result;
    } catch {
      /* Storage failures surface when a draft is written. */
    }
  }

  async function removeRecovery(active: Session, id: string, original?: Draft): Promise<void> {
    try {
      const removed = await drafts.remove(active.user_id, id, active.session_tag, original);
      if (profile !== active) return;
      if (!removed) {
        notice = words(
          '其他标签页已修改这条草稿，已保留最新内容。',
          'Another tab changed this draft. Its latest text has been kept.',
        );
        await readDrafts(active);
      } else if (original) {
        recoveryDrafts = recoveryDrafts.filter((item) => item !== original);
      }
    } catch {
      if (profile === active)
        actionError = words(
          '草稿清理失败，请重新核对。',
          'Could not remove this draft. Check it again.',
        );
    }
  }

  // Both paths must retire the same frozen request only on an acknowledged
  // write or an explicit rejection. Ambiguous failures keep its original ID.
  async function applyChange(active: Session, op: PendingOp): Promise<string> {
    const action = op.kind === 'purge' ? 'purge' : op.deleted ? 'delete' : 'restore';
    const key = `${op.id}:${op.baseRev}:${action}`;
    pendingChanges.set(key, op);
    let settled = false;
    try {
      if (op.kind === 'purge') {
        const note = await purgeNote(op);
        settled = true;
        return note.rev;
      }
      const result = await setDeleted(op);
      if (result.status === 'conflict' || !result.rev) throw Error('stale change');
      settled = true;
      return result.rev;
    } catch (error) {
      settled =
        error instanceof ApiError &&
        error.status === 409 &&
        error.retryable === false &&
        (op.kind === 'purge'
          ? error.code === 'PURGE_CONFLICT'
          : error.code === 'WEB_NOTE_CHANGED' || error.code === 'NOTE_PURGED');
      throw error;
    } finally {
      if (settled) {
        if (pendingChanges.get(key) === op) pendingChanges.delete(key);
        await operations.remove(active.user_id, op.opId).catch(() => {});
      }
    }
  }

  async function reconcileOperations(active: Session): Promise<void> {
    let receipts: Awaited<ReturnType<typeof operations.list>>;
    try {
      receipts = await operations.list(active);
    } catch {
      return;
    }
    if (profile !== active) return;
    if (receipts.stale) {
      notice = words(
        '有较早会话的删除或恢复操作尚未确认，请核对列表后重试。',
        'Some deletions or restores from an earlier session are unconfirmed. Check the list and retry.',
      );
    }
    for (const op of receipts.pending) {
      if (profile !== active || needsRecovery) return;
      if (!lockNote(op.id)) continue;
      try {
        await applyChange(active, op);
        if (profile === active && doc?.id === op.id) {
          doc = null;
          mobileEditor = false;
        }
      } catch (error) {
        if (profile !== active) return;
        actionError = handleError(error);
      } finally {
        unlockNote(active, op.id);
      }
    }
    if (profile === active && receipts.pending.length) void refreshList();
  }

  async function recover(draft: Draft): Promise<void> {
    cancelSection();
    const active = profile;
    const opened = doc;
    const serial = editSerial;
    const current = () =>
      profile === active &&
      doc === opened &&
      editSerial === serial &&
      !needsRecovery &&
      !composing &&
      !saving &&
      !noteOpening &&
      !pendingChange(draft.id);
    const navigation = noteAbort;
    if (!active || !(await flush()) || noteAbort !== navigation || !current()) return;
    showDrafts = false;
    if (draft.sessionTag !== active.session_tag || draft.epoch !== active.epoch) {
      await newNote(draft.content, { id: draft.id, original: draft });
      return;
    }
    noteAbort?.abort();
    const controller = new AbortController();
    noteAbort = controller;
    let previous: Note | null = null;
    if (draft.baseRev !== '0') {
      try {
        previous = await getNote(draft.id, controller.signal);
      } catch (error) {
        if (profile === active && sessionFailure(error)) {
          handleError(error);
          return;
        }
        /* The frozen revision is the original authority. */
      }
    }
    if (controller.signal.aborted || noteAbort !== controller || !current()) return;
    saveError = '';
    doc = {
      key: ++docKey,
      id: draft.id,
      rev: draft.baseRev,
      content: draft.content,
      confirmed: previous?.rev === draft.baseRev ? previous.content : '',
      note: previous?.rev === draft.baseRev ? previous : null,
      frozen:
        draft.opId && draft.frozenContent !== undefined
          ? { opId: draft.opId, content: draft.frozenContent }
          : undefined,
      recovery: { id: draft.id, original: draft },
    };
    recoveryDrafts = recoveryDrafts.filter((item) => item !== draft);
    mobileEditor = true;
    await tick();
    await editor?.focusEditor();
  }

  async function saveCopy(): Promise<void> {
    const active = profile;
    const current = doc;
    if (!current || !active || needsRecovery || saving || composing) return;
    doc = {
      key: ++docKey,
      id: crypto.randomUUID(),
      rev: '0',
      content: current.content,
      confirmed: '',
      note: null,
      recovery: { id: current.id },
    };
    saveError = '';
    void flush();
  }

  function toggleSelected(note: Summary): void {
    cancelSection();
    const next = new Set(selected);
    if (next.has(note.id)) next.delete(note.id);
    else next.add(note.id);
    selected = next;
  }

  function activeSummary(): Summary | undefined {
    if (!doc || doc.rev === '0') return undefined;
    const current = doc;
    const row = notes.find((note) => note.id === current.id);
    return {
      id: current.id,
      rev: current.rev,
      title: titleFrom(current.content),
      title_segments: [],
      hit_count: 0,
      snippet: '',
      segments: [],
      deleted: current.note?.deleted ?? row?.deleted ?? false,
      seq: current.note?.seq ?? row?.seq ?? '0',
      created_at: current.note?.created_at ?? row?.created_at ?? '',
      updated_at: current.note?.updated_at ?? row?.updated_at ?? '',
      conflict: current.note?.conflict ?? row?.conflict ?? null,
    };
  }

  async function changeRows(targets: Summary[], action: Change, strictUndo = false): Promise<void> {
    cancelSection();
    const active = profile;
    if (!active || !targets.length || actionBusy || !(await flush())) return;
    if (profile !== active || actionBusy || needsRecovery) return;
    actionBusy = true;
    actionError = '';
    notice = '';
    const completed: { note: Summary; deleted: boolean }[] = [];
    const failed = new Set<string>();
    for (const original of targets) {
      if (profile !== active || needsRecovery) break;
      const current = activeSummary();
      const target =
        !strictUndo && action !== 'purge' && current?.id === original.id ? current : original;
      const key = `${target.id}:${target.rev}:${action}`;
      if (!lockNote(target.id)) {
        failed.add(target.id);
        actionError = words(
          '此笔记正在编辑或等待确认，请稍后重试。',
          'This note is being edited or awaiting confirmation. Retry later.',
        );
        continue;
      }
      try {
        let data = pendingChanges.get(key);
        if (!data) {
          let content = '';
          if (action !== 'purge') {
            const note = await getNote(target.id);
            if (profile !== active || needsRecovery) break;
            if (note.rev !== target.rev) throw Error('stale note');
            content = note.content;
          }
          data = {
            kind: action === 'purge' ? 'purge' : 'delete',
            id: target.id,
            baseRev: target.rev,
            epoch: active.epoch,
            opId: crypto.randomUUID(),
            deleted: action !== 'restore',
            content,
          };
          await operations.put(active, data);
          if (profile !== active || needsRecovery) break;
        }
        const rev = await applyChange(active, data);
        if (profile !== active) break;
        completed.push({
          note: { ...target, rev, deleted: data.deleted },
          deleted: !data.deleted,
        });
        if (profile === active && doc?.id === target.id) {
          doc = null;
          mobileEditor = false;
        }
      } catch (error) {
        failed.add(target.id);
        if (profile === active)
          actionError =
            error instanceof ApiError
              ? handleError(error)
              : words(
                  '部分操作未完成，笔记可能已在其他设备上修改。请刷新后重试。',
                  'Some actions did not complete. Notes may have changed on another device. Refresh and retry.',
                );
      } finally {
        unlockNote(active, target.id);
      }
    }
    if (profile === active) {
      selected = failed;
      if (completed.length) {
        notice =
          action === 'purge'
            ? t('batchPurgedLocal', { count: completed.length })
            : action === 'delete'
              ? t('trashNotice', { total: completed.length })
              : words(
                  `已恢复 ${completed.length} 条笔记。`,
                  `Restored ${completed.length} note${completed.length === 1 ? '' : 's'}.`,
                );
        if (action !== 'purge' && !strictUndo) {
          undoActions = completed;
          clearTimeout(undoTimer);
          undoTimer = setTimeout(() => {
            undoActions = [];
          }, 12_000);
        }
      }
      void refreshList();
    }
    if (profile === active) actionBusy = false;
  }

  async function undo(): Promise<void> {
    const actions = undoActions;
    if (!actions.length) return;
    undoActions = [];
    await changeRows(
      actions.map((item) => item.note),
      actions[0].deleted ? 'delete' : 'restore',
      true,
    );
  }

  function deleteCurrent(action: Change): void {
    const target = activeSummary();
    if (!target) return;
    if (action === 'purge') askPurge([target]);
    else void changeRows([target], action);
  }

  function askPurge(targets: Summary[]): void {
    purgeTargets = targets;
    purgeDialog.showModal();
    cancelPurge?.focus();
  }

  function download(blob: Blob, name: string): void {
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 30_000);
  }

  function downloadText(source: string, name = 'note'): void {
    const safeName =
      name
        .replace(/[\u0000-\u001f\\/:*?"<>|]/g, '_')
        .slice(0, 80)
        .trim() || 'note';
    download(new Blob([source], { type: 'text/markdown;charset=utf-8' }), `${safeName}.md`);
  }

  async function copyText(source: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(source);
      notice = t('copied');
    } catch {
      actionError = words(
        '剪贴板不可用，请下载正文。',
        'The clipboard is unavailable. Download the text instead.',
      );
    }
  }

  async function exportNotes(single = false, textOnly = false): Promise<void> {
    const active = profile;
    if (!active) return;
    const target = doc;
    if (single && target && (!allowImages || !target.content.includes('djhx:attachment/sha256/'))) {
      downloadText(target.content, titleFrom(target.content));
      return;
    }
    if (actionBusy || !(await flush()) || profile !== active) return;
    actionBusy = true;
    actionError = '';
    try {
      const scope = single && target ? { noteIds: [target.id] } : { deleted: section === 'trash' };
      const blob = await downloadExport({
        epoch: active.epoch,
        ...scope,
        attachments: allowImages ? (textOnly ? 'text' : 'complete') : undefined,
      });
      if (profile === active) download(blob, `djhx-memo-${single ? 'note' : section}.zip`);
    } catch (error) {
      if (profile === active) {
        actionError = handleError(error);
        if (
          !textOnly &&
          allowImages &&
          confirm(
            words(
              '未能获取完整的图片包。是否改为导出纯文字？',
              'The complete image bundle was unavailable. Export text only?',
            ),
          )
        ) {
          actionBusy = false;
          await exportNotes(single, true);
        }
      }
    } finally {
      if (profile === active) actionBusy = false;
    }
  }

  function openImport(): void {
    notice = t('importFileRequirement');
    if (
      confirm(
        words(
          '选择一个 UTF-8 Markdown（.md）文件。导入的笔记将保存到此账号。',
          'Choose one UTF-8 Markdown (.md) file. The imported note will be saved to this account.',
        ),
      )
    )
      importInput.click();
  }

  async function importFile(): Promise<void> {
    const file = importInput.files?.[0];
    importInput.value = '';
    if (!file) return;
    const active = profile;
    actionError = '';
    if (!/\.md$/i.test(file.name) || file.size > 1024 * 1024) {
      actionError = t('importInvalid');
      return;
    }
    try {
      const content = new TextDecoder('utf-8', { fatal: true }).decode(await file.arrayBuffer());
      if (profile !== active) return;
      if (!content.trim()) {
        actionError = t('importEmpty');
        return;
      }
      await newNote(content);
    } catch {
      actionError = t('importReadFailed');
    }
  }

  async function uploadImage(
    file: ImageInput,
    source: string,
    from: number,
    to: number,
  ): Promise<void> {
    const active = profile;
    const current = doc;
    if (
      !active ||
      !current ||
      current.content !== source ||
      sendImageBusy ||
      composing ||
      needsRecovery
    )
      return;
    if (
      file === 'ATTACHMENT_BATCH_LIMIT' ||
      (Array.isArray(file) && file.length > MAX_IMAGE_BATCH)
    ) {
      actionError = t('imageBatchLimit');
      return;
    }
    if (!file || (Array.isArray(file) && (!file.length || file.some((item) => !item.size)))) {
      actionError = t('attachmentFormat');
      return;
    }
    const count = Array.isArray(file) ? file.length : 1;
    const before = source.slice(0, from);
    const after = source.slice(to);
    // Stand-ins preserve Markdown context and selection boundaries before any upload.
    const placeholder = '![](djhx:attachment/sha256/' + '0'.repeat(64) + '?h=1&w=1)';
    const proposed = imageBlock(Array<string>(count).fill(placeholder), before, after);
    if (!withinImageLimit(before + proposed + after)) {
      actionError = t('attachmentLimit');
      return;
    }
    const serial = editSerial;
    const target = editor;
    const valid = () => {
      if (profile !== active || doc !== current || editor !== target) return false;
      if (
        current.content !== source ||
        composing ||
        editSerial !== serial ||
        needsRecovery ||
        !allowImages ||
        !uploadLimit?.uploads_enabled ||
        current.note?.deleted ||
        deletingIds.has(current.id)
      ) {
        actionError = t('attachmentPosition');
        return false;
      }
      return true;
    };
    sendImageBusy = true;
    actionError = '';
    try {
      const files =
        typeof file === 'function' ? [await file()] : Array.isArray(file) ? file : [file];
      const refs: string[] = [];
      // The object API is content-addressed. Never delete a previously uploaded
      // object on failure: another note can already reference that digest.
      for (const item of files) {
        if (!valid()) return;
        const image = await prepareBrowserImage(item, uploadLimit?.max_file_bytes);
        if (!valid()) return;
        const output = await putImage(image, active.epoch);
        if (!valid()) return;
        const digest = output.digest.replace(/^sha256:/, '');
        if (!/^[a-f0-9]{64}$/.test(digest)) throw Error('imageRead');
        refs.push(`![](djhx:attachment/sha256/${digest}?h=${output.height}&w=${output.width})`);
      }
      const text = imageBlock(refs, before, after);
      if (new TextEncoder().encode(before + text + after).length > 1024 * 1024) {
        actionError = t('errorLarge');
        return;
      }
      if (!target?.insertImages(source, from, to, text)) {
        actionError = t('attachmentPosition');
        return;
      }
      imageSerial += 1;
    } catch (error) {
      if (profile === active && doc === current) {
        const code = error instanceof Error ? error.message : '';
        actionError =
          error instanceof ApiError
            ? handleError(error)
            : code === 'imageFormat' || code === 'imageAnimated'
              ? t('attachmentFormat')
              : code === 'imageSize' || code === 'imageOutput'
                ? t('attachmentResize')
                : t('attachmentReadFailed');
      }
    } finally {
      if (profile === active) sendImageBusy = false;
    }
  }

  async function fetchImage(digest: string, signal: AbortSignal): Promise<Blob> {
    const active = profile;
    if (!active || needsRecovery) throw Error('session ended');
    try {
      return await getImage(digest, active.epoch, signal);
    } catch (error) {
      // The viewer can still hold other verified blobs. End that session even
      // when the first rejection arrives from an offscreen image request.
      if (!signal.aborted && profile === active && error instanceof ApiError) {
        if (error.status === 401) handleError(new ApiError('AUTH_REQUIRED', 401));
        else if (error.code === 'SYNC_EPOCH_MISMATCH') handleError(error);
      }
      throw error;
    }
  }

  function openSettings(tab: Tab = 'account', note = false): void {
    if (!note) {
      shareAnchor = null;
      settings = {tab, noteId:null};
      return;
    }
    if (!profile || !doc || doc.note?.deleted || needsRecovery ||
        deletingIds.has(doc.id) || composing || !doc.content.trim()) return;
    const owner = profile;
    const {id,key,rev,content} = doc;
    const epoch = profile.epoch;
    const current = () => online && profile === owner && owner.epoch === epoch &&
      doc?.key === key && doc.id === id && !doc.note?.deleted && !needsRecovery &&
      !deletingIds.has(id) && settings?.snapshot?.key === key;
    // Keep private output independent of network and save status. Never
    // authorize publishing a revision that wasn't on screen at open time.
    shareAnchor = rev !== '0' ? {id,rev} : null;
    settings = {tab, noteId:id, snapshot:{
      source:content, title:currentTitle, key, serial:editSerial, unsaved: !!(isDirty || saving || rev === '0'),
      prepare:webCopy(content,rev === '0' ? undefined : id,fetchImage,current),
    }};
  }

  async function openShareNote(noteId: string): Promise<void> {
    settings = null;
    if (!(await flush())) return;
    if (!doc || doc.id !== noteId) await openNote({ id: noteId });
    else mobileEditor = true;
    await tick();
    if (doc?.id === noteId && profile) void openSettings('share', true);
  }

  function closePopovers(inside?: EventTarget | null, restore = false): void {
    for (const menu of document.querySelectorAll<HTMLDetailsElement>('details.popover[open]')) {
      if (inside instanceof Node && menu.contains(inside)) continue;
      menu.open = false;
      if (restore) menu.querySelector('summary')?.focus();
    }
  }

  function keys(event: KeyboardEvent): void {
    if (!profile || event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
    if (event.key === 'Escape' && document.querySelector('details.popover[open]')) {
      event.preventDefault();
      closePopovers(null, true);
      return;
    }
    if (!(event.ctrlKey || event.metaKey)) return;
    if (
      !event.shiftKey &&
      !event.altKey &&
      ['f', 'h'].includes(event.key.toLowerCase()) &&
      editor &&
      doc &&
      !settings &&
      !document.querySelector('dialog[open]')
    ) {
      event.preventDefault();
      mobileEditor = true;
      void editor.findTerm('', event.key.toLowerCase() === 'h');
      return;
    }
    if (event.key.toLowerCase() === 's') {
      event.preventDefault();
      void flush();
    }
    if (event.shiftKey && event.key.toLowerCase() === 'f') {
      event.preventDefault();
      mobileEditor = false;
      void tick().then(() => searchInput?.focus());
    }
  }

  function visibility(): void {
    if (document.visibilityState === 'visible') void refreshStatus();
    else if (doc && !composing) void storeDraft(doc);
  }

  // The editor handles accepted drops in capture. Guard empty and signed-out
  // views too, where no editor exists to prevent file navigation.
  function guardFileNavigation(event: DragEvent): void {
    const data = event.dataTransfer;
    if (event.defaultPrevented || !data || (!data.types.includes('Files') && !data.files.length))
      return;
    event.preventDefault();
    if (event.type === 'dragover') data.dropEffect = 'none';
  }

  function beforeClose(event: BeforeUnloadEvent): void {
    if (!isDirty) return;
    event.preventDefault();
    event.returnValue = '';
  }

  onMount(() => {
    // Older proxies may serve only /app and /web-api. The built-in brand works
    // independently of a welcome page and never needs an official service.
    void fetch('/instance/brand.json', {
      credentials: 'omit',
      redirect: 'error',
      cache: 'no-store',
    })
      .then(async (response) => {
        if (!response.ok || !response.headers.get('content-type')?.includes('application/json'))
          return;
        const data = await response.json();
        if (typeof data?.name === 'string') publicName = data.name.slice(0, 128);
        if (data?.logo === true) publicIcon = '/instance/logo';
      })
      .catch(() => {});

    try {
      preferences = loadPreferences(localStorage);
    } catch {
      /* Browser settings may disable storage. */
    }
    if (typeof BroadcastChannel === 'function') {
      sessionNotices = new BroadcastChannel('djhx-memo.web.session');
      sessionNotices.onmessage = (event) => {
        if (event.data !== 'changed' || !profile) return;
        if (doc && !composing) void storeDraft(doc, profile);
        forgetSession();
        endSession(t('authRequired'));
      };
    }
    void checkSession();
    const appearance = (event: MediaQueryListEvent) => {
      systemDark = event.matches;
    };
    const languageChange = () => {
      systemLanguage = navigator.language;
    };
    const connection = () => {
      online = navigator.onLine;
      if (online) {
        void refreshStatus(true);
        void flush();
      }
    };
    themeQuery.addEventListener('change', appearance);
    window.addEventListener('languagechange', languageChange);
    window.addEventListener('online', connection);
    window.addEventListener('offline', connection);
    const interval = setInterval(() => {
      if (document.visibilityState === 'visible') void refreshStatus();
    }, 30_000);
    return () => {
      themeQuery.removeEventListener('change', appearance);
      sessionNotices?.close();
      window.removeEventListener('languagechange', languageChange);
      window.removeEventListener('online', connection);
      window.removeEventListener('offline', connection);
      pageAbort?.abort();
      noteAbort?.abort();
      eventStream?.abort();
      clearTimeout(eventRetry);
      stopTimers();
      clearTimeout(searchTimer);
      clearTimeout(undoTimer);
      clearInterval(interval);
      sections.cancel();
    };
  });
</script>

<svelte:window
  on:pointerdown={(event) => closePopovers(event.target)}
  on:focusin={(event) => closePopovers(event.target)}
  on:click={(event) => {
    if (event.target instanceof Element && event.target.closest('.popover-menu button'))
      closePopovers();
  }}
  on:keydown={keys}
  on:dragover={guardFileNavigation}
  on:drop={guardFileNavigation}
  on:beforeunload={beforeClose}
/>
<svelte:document on:visibilitychange={visibility} />

{#if !profile}
  <main class="auth-shell">
    <section class="auth-sheet" aria-labelledby="auth-title">
      <header class="auth-brand">
        <img src={publicIcon} alt="" width="48" height="48" /><span>{mark}</span>
      </header>
      <h1 id="auth-title">{registerMode ? t('registerInvite') : words('登录账号', 'Sign in')}</h1>
      {#if authLoading}<p class="quiet" role="status">
          {words('正在检查登录状态…', 'Checking your session…')}
        </p>
      {:else}
        <form
          data-testid="login-form"
          class="auth-form"
          on:submit|preventDefault={() => void authenticate()}
        >
          <label
            >{t('username')}<input
              data-testid="auth-user"
              autocomplete="username"
              bind:value={username}
              maxlength="64"
              required
            /></label
          >
          <label
            >{t('password')}<input
              data-testid="auth-password"
              type="password"
              autocomplete={registerMode ? 'new-password' : 'current-password'}
              bind:value={password}
              required
            /></label
          >
          {#if registerMode}<label
              >{words('邀请码', 'Invitation code')}<input
                data-testid="auth-invite"
                autocomplete="off"
                bind:value={invite}
                required
              /></label
            >{/if}
          <details class="device-disclosure">
            <summary>{t('deviceName')}</summary>
            <label>{t('deviceName')}<input bind:value={deviceName} maxlength="80" /></label>
          </details>
          {#if authError}<p class="error-message" role="alert">{authError}</p>{/if}
          <button class="primary-button" data-testid="auth-submit" disabled={authBusy} type="submit"
            >{authBusy
              ? words('正在提交…', 'Connecting…')
              : registerMode
                ? t('registerSubmit')
                : t('loginSubmit')}</button
          >
          <button
            class="text-button"
            data-testid="auth-toggle"
            type="button"
            disabled={authBusy}
            on:click={() => {
              registerMode = !registerMode;
              authError = '';
            }}>{registerMode ? t('loginLink') : t('registerLink')}</button
          >
        </form>
      {/if}
    </section>
  </main>
{:else}
  <div class="app-shell" class:mobile-editor={mobileEditor}>
    <header class="app-header">
      <div class="app-header-inner">
        <div class="app-brand">
          <img src={publicIcon} alt="" width="32" height="32" /><span>{mark}</span>
        </div>
        <div class="account-actions">
          <button
            class="account-status"
            type="button"
            title={t('statusDetails')}
            on:click={() => (syncDetails = !syncDetails)}
            aria-expanded={syncDetails}
          >
            <Icon
              name={!online ? 'cloud-off' : lastChecked ? 'cloud-check' : 'cloud'}
              size={18}
            /><span
              >{!online
                ? words('离线', 'Offline')
                : lastChecked
                  ? words('已连接', 'Connected')
                  : words('检查连接', 'Checking')}</span
            >
          </button>
          <details class="popover account-popover">
            <summary
              class="account-button"
              data-testid="account-settings"
              aria-label={words('账号菜单', 'Account menu')}
            >
              <Icon name="user" size={18} /><span>{profile.username}</span><Icon
                name="chevron-down"
                size={14}
              />
            </summary>
            <div class="popover-menu">
              <div class="account-origin">
                <strong>{profile.username}</strong><small>{location.origin}</small>
              </div>
              <button type="button" data-testid="account-open" on:click={() => void openSettings()}
                ><Icon name="user" size={17} />{words('账号与设备', 'Account & devices')}</button
              >
              <button type="button" on:click={() => void openSettings('share')}
                ><Icon name="globe" size={17} />{t('shareManage')}</button
              >
              <button type="button" on:click={() => void openSettings('appearance')}
                ><Icon name="settings" size={17} />{words('偏好设置', 'Preferences')}</button
              >
              <button type="button" class="danger" on:click={() => void signOut()}
                ><Icon name="log-out" size={17} />{t('logout')}</button
              >
            </div>
          </details>
        </div>
      </div>
    </header>
    {#if syncDetails}
      <div class="sync-strip">
        <span>{words('最近连接', 'Last checked')} {time(lastChecked)}</span>
        <button
          class="small-button"
          type="button"
          disabled={statusBusy}
          on:click={() => void refreshStatus(true)}
          ><Icon name="refresh-cw" size={15} />{t('syncNow')}</button
        >
      </div>
    {/if}
    {#if recoveryDrafts.length}
      <div class="sync-strip recovery-strip">
        <span>{words('有尚未确认的浏览器草稿。', 'This browser has unconfirmed drafts.')}</span
        ><button
          data-testid="view-drafts"
          class="small-button"
          type="button"
          aria-expanded={showDrafts}
          on:click={() => (showDrafts = !showDrafts)}>{words('查看草稿', 'View drafts')}</button
        >
      </div>
      {#if showDrafts}<ul class="recovery-list">
          {#each recoveryDrafts as entry (`${entry.id}:${entry.storageKey}`)}<li>
              <span>{titleFrom(entry.content)}</span>
              <div class="inline-actions">
                <button class="small-button" type="button" on:click={() => void recover(entry)}
                  >{entry.sessionTag === profile.session_tag && entry.epoch === profile.epoch
                    ? words('打开恢复稿', 'Open draft')
                    : t('saveAsCopy')}</button
                ><button
                  class="small-button"
                  type="button"
                  on:click={() => downloadText(entry.content, titleFrom(entry.content))}
                  >{t('exportCurrent')}</button
                ><button
                  class="small-button danger"
                  type="button"
                  on:click={() => {
                    const active = profile;
                    if (!active) return;
                    void removeRecovery(active, entry.id, entry);
                  }}>{words('丢弃', 'Discard')}</button
                >
              </div>
            </li>{/each}
        </ul>{/if}
    {/if}
    {#if actionError || notice || undoActions.length || needsRecovery}
      <div class="workspace-feedback" role="status">
        {#if needsRecovery}<p class="error-message">
            {words(
              '服务器数据已恢复，请下载未提交正文后重新登录。',
              'The server was restored. Download unsaved text and sign in again.',
            )}
          </p>{/if}
        {#if actionError}<p class="error-message">{actionError}</p>{/if}
        {#if notice}<p>{notice}</p>{/if}
        {#if undoActions.length}<button
            class="small-button"
            data-testid="undo-delete"
            type="button"
            on:click={() => void undo()}>{t('undoShort')}</button
          >{/if}
        <button
          class="icon-button dismiss-message"
          type="button"
          aria-label={t('close')}
          on:click={() => {
            actionError = '';
            notice = '';
            undoActions = [];
          }}><Icon name="x" size={17} /></button
        >
      </div>
    {/if}
    <main class="workspace">
      <aside class="note-index" aria-label={t('noteList')}>
        <div class="index-tools">
          <div class="index-heading">
            <h1>{section === 'trash' ? t('trash') : t('allNotes')}</h1>
            {#if sectionWaiting}<span role="status" aria-label={t('opening')}>…</span>{/if}
            <button
              class="primary-button"
              data-testid="new-note"
              type="button"
              on:click={() => void newNote()}><Icon name="plus" size={17} />{t('newNote')}</button
            >
          </div>
          <label class="search-control"
            ><Icon name="search" size={18} /><input
              bind:this={searchInput}
              bind:value={query}
              on:input={search}
              on:keydown={(event) => navigateResults(event)}
              data-testid="search-notes"
              type="search"
              aria-label={t('searchNotes')}
              placeholder={t('searchNotes')}
              maxlength="256"
            /></label
          >
          {#if query.trim()}<label class="search-scope"
              >{words('搜索范围', 'Search in')}<select bind:value={searchScope} on:change={search}
                ><option value="current">{section === 'trash' ? t('trash') : t('allNotes')}</option
                ><option value="all">{words('笔记和回收站', 'Notes and trash')}</option></select
              ></label
            >{/if}
          <div class="index-menu">
            <button
              class="small-button"
              data-testid="show-trash"
              type="button"
              aria-pressed={section === 'trash'}
              on:click={() => void changeSection()}
              ><Icon name={section === 'trash' ? 'file-text' : 'recycle'} size={17} />{sectionWaiting
                ? t('cancel')
                : section === 'trash' ? t('allNotes') : t('trash')}</button
            >
            <button
              class="small-button"
              type="button"
              aria-pressed={multi}
              on:click={() => {
                cancelSection();
                multi = !multi;
                selected = new Set();
              }}
              ><Icon name="list-checks" size={17} />{multi ? t('cancel') : t('selectShort')}</button
            >
            <details class="popover index-popover">
              <summary class="icon-button" aria-label={t('noteActions')} title={t('noteActions')}
                ><Icon name="ellipsis" size={20} /></summary
              >
              <div class="popover-menu">
                <button data-testid="import-note" type="button" on:click={openImport}
                  ><Icon name="file-input" size={17} />{t('importNote')}</button
                ><button
                  data-testid="export-notes"
                  type="button"
                  on:click={() => void exportNotes()}
                  ><Icon name="file-output" size={17} />{section === 'trash'
                    ? t('exportTrashZip')
                    : t('exportNoteSetZip')}</button
                >
              </div>
            </details>
            <input
              bind:this={importInput}
              type="file"
              accept=".md,text/markdown"
              data-testid="import-file"
              hidden
              on:change={() => void importFile()}
            />
          </div>
          {#if multi}<div class="selection-tools">
              <button
                class="small-button"
                type="button"
                on:click={() => (selected = new Set(notes.map((note) => note.id)))}
                >{t('selectAllShort')}</button
              ><span>{t('selectedCount', { count: selected.size })}</span
              >{#if section === 'trash'}<button
                  class="small-button"
                  type="button"
                  disabled={actionBusy || !selectedNotes.length}
                  on:click={() =>
                    void changeRows(
                      selectedNotes.filter((note) => note.deleted),
                      'restore',
                    )}>{t('restoreNote')}</button
                ><button
                  class="small-button danger"
                  type="button"
                  disabled={actionBusy || !selectedNotes.length}
                  on:click={() => askPurge(selectedNotes.filter((note) => note.deleted))}
                  >{t('purgeNote')}</button
                >{:else}<button
                  class="small-button danger"
                  type="button"
                  disabled={actionBusy || !selectedNotes.length}
                  on:click={() =>
                    void changeRows(
                      selectedNotes.filter((note) => !note.deleted),
                      'delete',
                    )}>{words('移入回收站', 'Move to trash')}</button
                >{/if}
            </div>{/if}
        </div>
        {#if sectionError}
          <div class="index-feedback error-message" role="alert">
            {sectionError}
            <button class="small-button" type="button" on:click={() => void changeSection()}>
              {t('retry')}
            </button>
          </div>
        {/if}
        <div class="note-results" bind:this={noteResults} aria-busy={listBusy || sectionWaiting}>
          {#if listError}<p class="index-feedback error-message" role="alert">
              {listError}
              <button class="small-button" type="button" on:click={() => void refreshList()}
                >{t('retry')}</button
              >
            </p>{/if}
          {#if listBusy && !notes.length}
            <div
              class="skeleton-list"
              role="status"
              aria-label={words('正在读取笔记', 'Loading notes')}
            >
              <i></i><i></i><i></i>
            </div>
          {:else}
            <ul class="note-list" bind:this={resultList}>
              {#each notes as note, index (note.id)}
                <li data-note-id={note.id} class:row-active={doc?.id === note.id}>
                  {#if multi}<input
                      class="row-select"
                      type="checkbox"
                      aria-label={note.title || t('emptyNoteTitle')}
                      checked={selected.has(note.id)}
                      on:change={() => toggleSelected(note)}
                    />{/if}
                  <button
                    class="note-row"
                    data-testid="note-row"
                    on:keydown={(event) => navigateResults(event, index)}
                    type="button"
                    aria-current={doc?.id === note.id ? 'true' : undefined}
                    on:click={() => (multi ? toggleSelected(note) : void openNote(note))}
                  >
                    <span class="note-row-title"
                      >{#if query.trim() && note.title_segments?.length}{#each note.title_segments as segment}{#if segment.hit}<mark
                              >{segment.text}</mark
                            >{:else}{segment.text}{/if}{/each}{:else}{note.title ||
                          t('emptyNoteTitle')}{/if}</span
                    >
                    {#if note.segments?.length}<span class="note-excerpt"
                        >{#each note.segments as segment}{#if segment.hit}<mark>{segment.text}</mark
                            >{:else}{segment.text}{/if}{/each}</span
                      >{:else if note.snippet}<span class="note-excerpt">{note.snippet}</span>{/if}
                    <span class="row-meta"
                      >{#if query.trim()}<span>{t('matches', { count: note.hit_count })}</span>{/if}
                      {time(note.updated_at)}
                      {#if note.conflict}<span
                          class="conflict-label"
                          title={conflictTitle(note.conflict)}>{t('conflictCopy')}</span
                        >{/if}{#if query.trim() && searchScope === 'all'}<span
                          >{note.deleted ? t('trash') : t('allNotes')}</span
                        >{/if}</span
                    >
                  </button>
                </li>
              {:else}
                {#if !listError}<li class="index-feedback quiet">
                    {query.trim()
                      ? t('searchNoResults')
                      : section === 'trash'
                        ? t('emptyTrash')
                        : t('noNotesYet')}
                  </li>{/if}
              {/each}
            </ul>
          {/if}
          {#if nextCursor}<button
              class="small-button more-button"
              type="button"
              disabled={listBusy}
              on:click={() => void refreshList(true)}>{words('加载更多', 'Load more')}</button
            >{/if}
        </div>
      </aside>

      <section class="editor-area" aria-label={t('noteEditor')}>
        {#if noteOpening}
          <div class="empty-editor" role="status">
            <Icon name="file-text" size={35} />{words('正在打开笔记…', 'Opening note…')}
          </div>
        {:else if doc}
          <header class="document-heading">
            <button
              class="icon-button back-button"
              data-testid="back-to-list"
              type="button"
              aria-label={t('noteList')}
              on:click={() => void returnToList()}><Icon name="arrow-left" /></button
            >
            <div class="document-caption">
              <h2>{currentTitle}</h2>
              <div class="document-meta">
                <span class="save-state" data-testid="save-status" role="status"
                  >{saveError
                    ? t('saveFailed')
                    : saving
                      ? words('等待服务器确认', 'Waiting for the server')
                      : isDirty
                        ? !online
                          ? words('离线，等待重试', 'Offline, pending retry')
                          : words('编辑中', 'Editing')
                        : doc.rev === '0'
                          ? t('draftShort')
                          : words('已保存到服务器', 'Saved to server')}</span
                >
                {#if doc.note?.deleted}<span class="conflict-label">{t('trash')}</span>{/if}
                {#if doc.conflict || doc.note?.conflict}<span
                    class="conflict-label"
                    title={conflictTitle(doc.note?.conflict ?? null)}>{t('conflictCopy')}</span
                  >{/if}
                {#if sendImageBusy}<span>{words('正在上传图片…', 'Uploading image…')}</span>{/if}
              </div>
            </div>
            {#if !doc.note?.deleted && !needsRecovery && !deletingIds.has(doc.id)}
              <button
                data-testid="share-note"
                disabled={composing || !doc.content.trim() || sendImageBusy}
                class="small-button share-action"
                aria-label={t('shareNote')}
                title={t('shareNote')}
                type="button"
                on:click={() => void openSettings('share', true)}
                ><Icon name="globe" size={17} /><span>{words('分享', 'Share')}</span></button
              >
            {/if}
            {#if doc.note?.deleted}
              <button class="primary-button" type="button" data-testid="restore-note"
                disabled={actionBusy || needsRecovery || deletingIds.has(doc.id)}
                on:click={() => deleteCurrent('restore')}
                ><Icon name="rotate-ccw" size={17} />{t('restoreNote')}</button>
            {/if}
            <details class="popover note-popover">
              <summary
                class="icon-button"
                data-testid="note-actions"
                aria-label={t('noteActions')}
                title={t('noteActions')}><Icon name="ellipsis" size={22} /></summary
              >
              <div class="popover-menu">
                <button
                  data-testid="export-note"
                  type="button"
                  on:click={() => void exportNotes(true)}
                  ><Icon name="file-output" size={17} />{t('exportCurrentNote')}</button
                >
                <button type="button" on:click={() => doc && void copyText(doc.content)}
                  ><Icon name="copy" size={17} />{t('copyMarkdownSource')}</button
                >
                {#if doc.note?.deleted}<button
                    class="danger"
                    data-testid="purge-note"
                    type="button"
                    on:click={() => deleteCurrent('purge')}
                    ><Icon name="trash-2" size={17} />{t('purgeNote')}</button
                  >
                {:else if doc.rev !== '0'}<button
                    class="danger"
                    data-testid="delete-note"
                    type="button"
                    on:click={() => deleteCurrent('delete')}
                    ><Icon name="trash-2" size={17} />{words('移入回收站', 'Move to trash')}</button
                  >{/if}
              </div>
            </details>
            <button
              class="icon-button close-note"
              type="button"
              title={t('close')}
              aria-label={t('close')}
              on:click={() => void closeNote()}><Icon name="x" size={21} /></button
            >
          </header>
          {#if saveError || storageError}
            <div class="save-feedback" role="alert">
              <span>{saveError || storageError}</span>{#if saveError}<button
                  class="small-button"
                  type="button"
                  on:click={() => void flush()}>{t('retrySave')}</button
                ><button class="small-button" type="button" on:click={() => void saveCopy()}
                  >{t('saveAsCopy')}</button
                >{/if}<button
                class="small-button"
                type="button"
                on:click={() => doc && downloadText(doc.content, currentTitle)}
                >{t('exportCurrent')}</button
              >
            </div>
          {/if}
          {#key doc.key}
            <NotebookEditor
              initialPosition={savedPosition(doc)}
              bind:this={editor}
              value={doc.content}
              title={currentTitle}
              {language}
              {preferences}
              {composing}
              allowImages={allowImages && !needsRecovery}
              imageSession={profile.session_tag}
              {imageSerial}
              canUploadImages={!!uploadLimit?.uploads_enabled && !sendImageBusy}
              readOnly={!!doc.note?.deleted || needsRecovery || deletingIds.has(doc.id)}
              deleted={!!doc.note?.deleted}
              copySource={() => doc && void copyText(doc.content)}
              onChange={edit}
              onBlur={() => void flush()}
              onComposition={composition}
              onPreference={preference}
              onImage={(...args) => void uploadImage(...args)}
              {fetchImage}
            />
          {/key}
        {:else}
          <div class="empty-editor">
            <Icon name="file-text" size={44} />
            <h2>{words('打开一篇笔记', 'Open a note')}</h2>
            <p>
              {words('从列表选择笔记，或新建一篇。', 'Choose from your notes or start a new one.')}
            </p>
            <button class="outline-button" type="button" on:click={() => void newNote()}
              ><Icon name="plus" size={17} />{t('newNote')}</button
            >
          </div>
        {/if}
      </section>
    </main>
    <dialog
      class="settings-sheet confirm-sheet"
      bind:this={purgeDialog}
      aria-labelledby="purge-title"
    >
      <header class="dialog-header">
        <h2 id="purge-title">
          {purgeTargets.length === 1
            ? t('purgeConfirm')
            : t('purgeConfirmBatch', { count: purgeTargets.length })}
        </h2>
      </header>
      <div class="settings-content">
        <p>{t('purgeHelp')}</p>
        <div class="inline-actions dialog-actions">
          <button
            class="outline-button"
            type="button"
            bind:this={cancelPurge}
            on:click={() => purgeDialog.close()}>{t('cancel')}</button
          ><button
            data-testid="confirm-purge"
            class="danger-button"
            type="button"
            on:click={() => {
              purgeDialog.close();
              void changeRows(purgeTargets, 'purge');
            }}>{t('purgeNote')}</button
          >
        </div>
      </div>
    </dialog>
    {#if settings}
      <Settings
        session={profile}
        {online}
        {language}
        {preferences}
        tab={settings.tab}
        noteId={settings.noteId}
        noteTitle={settings.snapshot?.title ?? currentTitle}
        snapshot={settings.snapshot}
        confirmed={!!shareAnchor && !isDirty && !saving && !composing && doc?.rev === shareAnchor.rev &&
          doc.content === settings.snapshot?.source && editSerial === settings.snapshot?.serial}
        waiting={isDirty || saving || composing}
        failed={!!saveError || !!doc?.rejected}
        refreshing={statusBusy}
        onRefresh={() => refreshStatus(true, true)}
        noteTitles={labels}
        {allowShare}
        {manageShare}
        {allowImages}
        {shareAnchor}
        onOpenShareNote={openShareNote}
        onPreference={preference}
        onClose={() => (settings = null)}
        onLogout={() => void signOut()}
        onSessionLost={() => {
          sessionNotices?.postMessage('changed');
          handleError(new ApiError('AUTH_REQUIRED', 401));
        }}
        onError={handleError}
      />
    {/if}
  </div>
{/if}
