<script lang="ts">
  import { authenticationAccepted } from './lib/account-state';
  import { brandNames } from './lib/brand';
  import { onMount, onDestroy, tick } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import Editor from './Editor.svelte';
  import type { EditorView } from '@codemirror/view';
  import { Transaction } from '@codemirror/state';
  import { isolateHistory } from '@codemirror/commands';
  import OutlineList from './OutlineList.svelte';
  import { splitScroll } from './lib/split-scroll';
  import { installImageDrop, type DroppedImage, type NativeImageDrop } from './lib/image-drop';
  import GlobalSearch from './GlobalSearch.svelte';
  import Help from './Help.svelte';
  import ShareDialog from './ShareDialog.svelte';
  import { nativeCopy } from './lib/native-copy';
  import ImageStorage from './ImageStorage.svelte';
  import StorageBackup from './StorageBackup.svelte';
  import ScheduledBackup from './ScheduledBackup.svelte';
  import StorageOverview from './StorageOverview.svelte';
  import Icon from './Icon.svelte';
  import Updates from './Updates.svelte';
  import SettingsNav from './SettingsNav.svelte';
  import { categories, type Category } from './lib/settings-navigation';
  import {
    updateStatus,
    updatePrompt,
    updateFeedback,
    updateErrors,
    refreshUpdates,
    watchUpdates,
    installingUpdate,
    readyForInstall,
  } from './lib/update-state';
  import { installAfterSave, runUpdateCommand, updateCommandPending } from './lib/update-commands';
  import {
    call,
    native,
    confirmSettingsRemoval,
    errorText,
    errorMessageText,
    coreErrorText,
    decodeCore,
  } from './lib/bridge';
  import { previewFrameKey } from './lib/attachment-preview';
  import { ImageLayouts } from './lib/image-layout';
  import {
    frameForPreview,
    withdrawImages,
    NativeFrames,
    type ImageFrame,
  } from './lib/native-frames';
  import { previewQueue } from './lib/preview-queue';
  import { previewContent } from './lib/preview-content';
  import { imageActions } from './lib/image-actions';
  import { nativePictures } from './lib/native-pictures';
  import { EditorSession } from './lib/editor-session';
  import { StatusRefresh, type RefreshIssue, type RefreshRequest } from './lib/status-refresh';
  import { NoteNavigation } from './lib/note-navigation';
  import { draftTitle, noteExcerpt, sameNoteList } from './lib/note-list';
  import { SectionAnchors, SectionNavigation } from './lib/section-navigation';
  import PreviewFind from './PreviewFind.svelte';
  import { previewSelection } from './lib/preview-selection';
  import { DraftFocus, trayRestoreTimeoutMs, waitForTrayPaint } from './lib/draft-focus';
  import { ProjectionController, type DisplayedDocument } from './lib/projection-controller';
  import { clearRevoking, receiptIsCurrent } from './lib/devices';
  import type { Heading } from './lib/headings';
  import { characterCount } from './lib/character-count';
  import type { CodeHighlights } from './lib/code-highlights';
  import { isLargeNote } from './lib/note-size';
  import {
    PreviewState,
    taskSnapshotMatches,
    toggledTask,
    type PreviewSnapshot,
  } from './lib/preview-state';
  import {
    createTranslator,
    LocalizedError,
    type Message,
    type MessageKey,
    type MessageArgs,
  } from './lib/i18n';
  import {
    DEFAULT_SERVER_URL,
    defaultPreferences,
    resolveLanguage,
    resolveTheme,
    formatTime,
    profileLabel,
    type Preferences,
  } from './lib/preferences';
  import type {
    AppState,
    Device,
    EditorFindApi,
    Note,
    Profile,
    RuntimeInfo,
    SearchHit,
    ShareTarget,
  } from './lib/types';

  type NativePresentation = {
    language: Preferences['language'];
    theme: Preferences['theme'];
    time_zone: Preferences['timeZone'];
    markdown_lint_enabled: boolean;
    split_scroll_sync: boolean;
    editor_mode: Preferences['editorMode'];
    outline_visible: boolean;
    note_list_visible: boolean;
  };
  let preferences: Preferences = { ...defaultPreferences };
  let listVisible = true;
  let presentationWrites = Promise.resolve();
  let preferenceTransfer = false;
  let transferCanceled = false;
  let purgeConfirmation: { id: string; profile: string; generation: string } | null = null;
  type ShareSelection = ShareTarget & {
    snapshot?: {
      source: string;
      title: string;
      document: number;
      unsaved: boolean;
      inputRevision: number;
      selection?: string;
      prepare: ReturnType<typeof nativeCopy>;
    };
  };
  let shareTarget: ShareSelection | null = null;
  $: if (
    shareTarget &&
    (state?.profile.id !== shareTarget.profile ||
      (state?.share_session ?? '') !== shareTarget.session ||
      (shareTarget.snapshot
        ? activeMismatch ||
          editor.note?.deleted ||
          state?.profile.read_only ||
          shareTarget.snapshot.document !== documentKey ||
          shareTarget.snapshot.selection !== state?.attachments?.selection_revision ||
          (shareTarget.note && editor.note?.id !== shareTarget.note.id)
        : !settings || settingsTab !== 'sync'))
  )
    shareTarget = null;

  function shareIssue(
    target: ShareSelection,
    session: EditorSession,
    sync: AppState['sync'] | undefined,
  ) {
    const snapshot = target.snapshot;
    const note = session.note;
    if (
      !snapshot ||
      session.content !== snapshot.source ||
      session.inputRevision !== snapshot.inputRevision
    )
      return 'shareReview';
    if (session.error) return 'shareSaveFailed';
    if (session.unsaved || session.saving || session.composing) return 'shareSaving';
    if (
      !note ||
      note.generation !== target.note?.generation ||
      note.content !== snapshot.source ||
      note.deleted ||
      note.purge_state === 'purged' ||
      note.purge_state === 'pending'
    )
      return 'shareReview';
    if (note.sync_state === 'synced') return null;
    if (note.sync_state === 'blocked' || sync?.state === 'error' || sync?.state === 'offline')
      return 'shareSyncFailed';
    return 'shareAwaiting';
  }
  function openShare(noteMode: boolean): void {
    const profile = state?.profile.id;
    const session = state?.share_session ?? '';
    if (!state || !profile) return;
    if (!noteMode) {
      if (session) shareTarget = { profile, session };
      return;
    }
    if (
      editor.composing ||
      state.profile.read_only ||
      editor.note?.deleted ||
      activeMismatch ||
      !editor.content.trim()
    )
      return;
    // Freeze the private copy independently of cloud publishing. In
    // particular, opening this panel never flushes or publishes a draft.
    const source = editor.content;
    shareTarget = {
      profile,
      session,
      note: editor.note ?? undefined,
      snapshot: {
        source,
        title,
        document: documentKey,
        unsaved: !editor.note || editor.unsaved || editor.saving,
        inputRevision: editor.inputRevision,
        selection: state.attachments?.selection_revision,
        prepare: nativeCopy(profile, editor.note, source),
      },
    };
  }
  function setListVisible(visible: boolean): void {
    listVisible = visible;
    closeMenus();
    persistPresentation();
  }
  async function confirmPurge(): Promise<void> {
    const target = purgeConfirmation;
    if (!target) return;
    await editor.flush();
    const result = await call<Note>({
      action: 'purge',
      profile_id: target.profile,
      id: target.id,
      expected_generation: target.generation,
    });
    purgeConfirmation = null;
    await editor.open(result.purge_state === 'purged' ? null : result);
    if (result.purge_state === 'purged') {
      enterWelcome();
      documentKey++;
    } else {
      enterNote();
    }
    await refreshState(true);
    notify(result.purge_state === 'purged' ? 'purgeDone' : 'purgeRequested');
  }
  let systemLanguage = navigator.language;
  const colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
  let browserDark = colorScheme.matches;
  let nativeSystemDark: boolean | null = null;
  let presentationReady = false;
  let queryingAppearance = false;
  $: systemDark = nativeSystemDark ?? browserDark;
  async function refreshSystemAppearance(): Promise<void> {
    if (queryingAppearance) return;
    queryingAppearance = true;
    try {
      nativeSystemDark = await native<boolean | null>('system_appearance');
    } catch {
      nativeSystemDark = null;
    } finally {
      queryingAppearance = false;
    }
  }
  $: language = resolveLanguage(preferences.language, systemLanguage);
  $: activeTheme = resolveTheme(preferences.theme, systemDark);
  $: t = createTranslator(language);
  $: {
    document.documentElement.lang = language;
    document.title = brandNames[language === 'zh-CN' ? 'zh-CN' : 'en'];
    document.documentElement.dataset.theme = activeTheme;
    document.documentElement.style.colorScheme = activeTheme;
    if (presentationReady)
      void native('set_presentation', {
        language,
        activeTheme,
        theme: preferences.theme,
        systemDark: nativeSystemDark,
      }).catch(() => {});
  }
  function updatePreferences(): void {
    preferences = { ...preferences };
    if (preferences.theme === 'system') void refreshSystemAppearance();
    persistPresentation();
  }
  let committingPreference = false;
  let preferenceRetry: Partial<Preferences> | null = null;
  async function commitPreference(change: Partial<Preferences>) {
    if (preferenceTransfer || committingPreference || $installingUpdate) return;
    committingPreference = true;
    preferenceRetry = null;
    presentationWrites = presentationWrites
      .then(async () => {
        const next = { ...preferences, ...change };
        await native<void>('write_presentation', { display: presentation(next) });
        preferences = { ...preferences, ...change };
        if (next.theme === 'system') void refreshSystemAppearance();
      })
      .catch(() => {
        if (!settings) failure = new LocalizedError('preferencesFailed');
        preferenceRetry = change;
      });
    try {
      await presentationWrites;
    } finally {
      committingPreference = false;
    }
  }
  function choosePreference(key: 'language' | 'timeZone', control: HTMLSelectElement) {
    const next = control.value;
    control.value = preferences[key];
    void commitPreference({ [key]: next });
  }
  function togglePreference(
    key: 'markdownLintEnabled' | 'splitScrollSync',
    control: HTMLInputElement,
  ) {
    control.checked = preferences[key];
    void commitPreference({ [key]: !preferences[key] });
  }
  const themes = ['system', 'light', 'dark'] as const;
  function presentation(preferences: Preferences): NativePresentation {
    return {
      language: preferences.language,
      theme: preferences.theme,
      time_zone: preferences.timeZone,
      markdown_lint_enabled: preferences.markdownLintEnabled,
      split_scroll_sync: preferences.splitScrollSync,
      editor_mode: preferences.editorMode,
      outline_visible: preferences.outlineVisible,
      note_list_visible: listVisible,
    };
  }
  function persistPresentation(): void {
    presentationWrites = presentationWrites
      .then(() => native<void>('write_presentation', { display: presentation(preferences) }))
      .catch(() => {
        failure = new LocalizedError('preferencesFailed');
      });
  }
  async function readNativePresentation(): Promise<void> {
    try {
      applyNativePresentation(await native<NativePresentation>('read_presentation'));
    } catch {
      failure = new LocalizedError('preferencesFailed');
    } finally {
      presentationReady = true;
    }
  }
  function applyNativePresentation(display: NativePresentation): void {
    preferences = {
      language: display.language,
      theme: display.theme,
      timeZone: display.time_zone,
      markdownLintEnabled: display.markdown_lint_enabled,
      splitScrollSync: display.split_scroll_sync,
      editorMode: display.editor_mode,
      outlineVisible: display.outline_visible,
    };
    listVisible = display.note_list_visible;
    mode = preferences.editorMode;
  }
  async function transferPreferences(importing: boolean): Promise<void> {
    if (preferenceTransfer) return;
    transferCanceled = false;
    preferenceTransfer = true;
    try {
      await presentationWrites;
      if (importing) {
        const display = await native<NativePresentation | null>('import_preferences');
        if (display) {
          applyNativePresentation(display);
          preferenceRetry = null;
          await refreshUpdates();
          notify('preferencesImported');
        } else transferCanceled = true;
      } else if (await native<boolean>('export_preferences')) {
        notify('preferencesExported');
      } else transferCanceled = true;
    } catch (error) {
      const messages: Record<string, MessageKey> = {
        STORAGE_FORMAT_INVALID: 'preferencesInvalid',
        STORAGE_VERSION_UNSUPPORTED: 'preferencesInvalid',
        STORAGE_LIMIT_EXCEEDED: 'preferencesTooLarge',
        STORAGE_TARGET_EXISTS: 'preferencesTargetExists',
        STORAGE_BUSY: 'preferencesBusy',
      };
      failure = new LocalizedError(messages[String(error)] ?? 'preferencesFailed');
    } finally {
      preferenceTransfer = false;
    }
  }

  let state: AppState | null = null;
  let runtime: RuntimeInfo | null = null;
  let notes: Note[] = [];
  let selecting = false;
  let selectNotesButton: HTMLButtonElement;
  let selectionExitButton: HTMLButtonElement;
  let selection = new Set<string>();
  type BatchResult = {
    results: {
      id: string;
      ok: boolean;
      note?: Note;
      error?: { code: string; message: string };
    }[];
  };
  type BatchPurgeResult = {
    results: {
      id: string;
      ok: boolean;
      purge_state?: 'purged' | 'pending';
      error?: { code: string; message: string };
    }[];
  };
  let undoGroup: { profile: string; notes: Note[]; deleted: boolean } | null = null;
  let purgeBatchConfirmation: {
    profile: string;
    items: { id: string; generation: string }[];
  } | null = null;
  let undoTimer: ReturnType<typeof setTimeout> | undefined;
  function clearListActions(): void {
    selecting = false;
    selection = new Set();
  }
  function clearUndo(): void {
    clearTimeout(undoTimer);
    undoGroup = null;
  }
  function toggleSelection(id: string): void {
    selection = new Set(selection);
    if (selection.has(id)) selection.delete(id);
    else selection.add(id);
  }
  function restartUndoTimer(): void {
    clearTimeout(undoTimer);
    if (undoGroup) undoTimer = setTimeout(clearUndo, 8000);
  }
  function offerUndo(profile: string, saved: Note[], deleted: boolean): void {
    if (!saved.length) return;
    clearUndo();
    undoGroup = { profile, notes: saved, deleted };
    // Keep the action available while focused/hovered for keyboard and assistive use.
    restartUndoTimer();
  }
  async function batchTrash(targets = notes.filter((n) => selection.has(n.id))): Promise<void> {
    const profile = state!.profile.id;
    await editor.finishLifecycle(async () => {
      targets = targets.map((n) => (n.id === editor.note?.id ? editor.note! : n));
      const result = await call<BatchResult>({
        action: 'batch_set_deleted',
        profile_id: profile,
        deleted: true,
        items: targets.map((n) => ({ id: n.id, expected_generation: n.generation })),
      });
      const saved = result.results.flatMap((r) => (r.ok && r.note ? [r.note] : []));
      selection = new Set(result.results.filter((r) => !r.ok).map((r) => r.id));
      selecting = selection.size > 0;
      if (saved.some((n) => n.id === editor.note?.id)) {
        await editor.open(null);
        enterWelcome();
        documentKey++;
      }
      if (saved.length) notice = null;
      offerUndo(profile, saved, false);
      await refreshState(true);
      if (saved.length !== result.results.length)
        notify('batchResult', {
          count: saved.length,
          failed: result.results.length - saved.length,
        });
    });
  }
  async function batchRestore(targets = notes.filter((n) => selection.has(n.id))): Promise<void> {
    const profile = state!.profile.id;
    await editor.finishLifecycle(async () => {
      targets = targets.map((n) => (n.id === editor.note?.id ? editor.note! : n));
      const result = await call<BatchResult>({
        action: 'batch_set_deleted',
        profile_id: profile,
        deleted: false,
        items: targets.map((n) => ({ id: n.id, expected_generation: n.generation })),
      });
      const saved = result.results.flatMap((r) => (r.ok && r.note ? [r.note] : []));
      selection = new Set(result.results.filter((r) => !r.ok).map((r) => r.id));
      selecting = selection.size > 0;
      if (saved.some((n) => n.id === editor.note?.id)) {
        await editor.open(null);
        enterWelcome();
        documentKey++;
      }
      if (saved.length) notice = null;
      offerUndo(profile, saved, true);
      await refreshState(true);
      if (saved.length !== result.results.length)
        notify('batchResult', {
          count: saved.length,
          failed: result.results.length - saved.length,
        });
    });
  }
  function openBatchPurgeConfirmation(): void {
    if (!state) return;
    const targets = notes.filter((n) => selection.has(n.id));
    if (!targets.length) return;
    purgeBatchConfirmation = {
      profile: state.profile.id,
      items: targets.map((n) => ({ id: n.id, generation: n.generation })),
    };
  }
  async function confirmBatchPurge(): Promise<void> {
    const target = purgeBatchConfirmation;
    if (!target) return;
    if (target.profile !== state?.profile.id) throw new LocalizedError('profileChanged');
    const account = state?.profile.kind === 'account';
    await editor.finishLifecycle(async () => {
      const result = await call<BatchPurgeResult>({
        action: 'batch_purge',
        profile_id: target.profile,
        items: target.items.map((item) => ({
          id: item.id,
          expected_generation: item.generation,
        })),
      });
      purgeBatchConfirmation = null;
      const purged = result.results.filter((r) => r.ok && r.purge_state === 'purged').length;
      const pending = result.results.filter((r) => r.ok && r.purge_state === 'pending').length;
      const failed = result.results.filter((r) => !r.ok).length;
      const currentId = editor.note?.id;
      const currentSucceeded =
        currentId !== undefined &&
        result.results.some(
          (r) =>
            r.id === currentId &&
            r.ok &&
            (r.purge_state === 'purged' || r.purge_state === 'pending'),
        );
      if (currentSucceeded) {
        await editor.open(null);
        enterWelcome();
        documentKey++;
      }
      // Keep failed items selected so the user can review and retry.
      selection = new Set(result.results.filter((r) => !r.ok).map((r) => r.id));
      selecting = selection.size > 0;
      await refreshState(true);
      const key =
        failed > 0
          ? account
            ? 'batchPurgedFailed'
            : 'batchPurgedLocalFailed'
          : account
            ? 'batchPurged'
            : 'batchPurgedLocal';
      notify(key, { purged, pending, count: purged, failed });
    });
  }
  async function undoTrash(): Promise<void> {
    const group = undoGroup;
    if (!group || group.profile !== state?.profile.id) {
      clearUndo();
      return;
    }
    clearUndo();
    const result = await call<BatchResult>({
      action: 'batch_set_deleted',
      profile_id: group.profile,
      deleted: group.deleted,
      items: group.notes.map((n) => ({ id: n.id, expected_generation: n.generation })),
    });
    await refreshState(true);
    const count = result.results.filter((r) => r.ok).length;
    notify('undoResult', { count, failed: result.results.length - count });
  }
  let pendingMarkdown: {
    profile: string;
    request: string;
    filename: string;
    bytes_base64: string;
  } | null = null;
  let markdownConfirmProfile: Profile | null = null;
  async function importMarkdown(confirmed = false): Promise<void> {
    const profile = state!.profile;
    if (!pendingMarkdown) {
      if (!confirmed) {
        markdownConfirmProfile = profile;
        return;
      }
      const request = crypto.randomUUID();
      const picked = await native<{ filename: string; bytes_base64: string } | null>(
        'pick_markdown',
      );
      if (!picked) return;
      pendingMarkdown = { profile: profile.id, request, ...picked };
    }
    const pending = pendingMarkdown;
    if (pending.profile !== state!.profile.id) {
      pendingMarkdown = null;
      throw new LocalizedError('profileChanged');
    }
    await editor.finishLifecycle(async () => {
      let note: Note;
      try {
        note = await call<Note>({
          action: 'import_markdown',
          profile_id: pending.profile,
          request_id: pending.request,
          filename: pending.filename,
          bytes_base64: pending.bytes_base64,
        });
      } catch (error) {
        const code = (error as { detail?: { code?: string } })?.detail?.code;
        if (
          code &&
          [
            'IMPORT_INVALID_FILE',
            'IMPORT_INVALID_ENCODING',
            'IMPORT_EMPTY',
            'NOTE_TOO_LARGE',
            'PROFILE_CHANGED',
            'RECOVERY_REQUIRED',
          ].includes(code)
        )
          pendingMarkdown = null;
        throw error;
      }
      pendingMarkdown = null;
      await editor.open(note);
      enterNote();
      documentKey++;
      trash = false;
      query = '';
      clearListActions();
      await refreshState(true);
      notify('importedMarkdown', {
        space: profileLabel(profile, t, language, preferences.timeZone),
      });
    });
  }
  let query = '';
  let trash = false;
  let sectionWaiting = false;
  let notesList: HTMLElement;
  const anchors = new SectionAnchors();
  const sections = new SectionNavigation((visible) => (sectionWaiting = visible));
  let retrySection: { target: boolean; error: unknown } | null = null;
  let mode: 'source' | 'preview' | 'split' = preferences.editorMode;
  const narrowQuery = window.matchMedia('(max-width: 850px)');
  let narrow = narrowQuery.matches;
  let previewPane: HTMLElement;
  let previewFind: PreviewFind | undefined;
  $: effectiveMode = editor.note?.deleted
    ? 'preview'
    : narrow && mode === 'split'
      ? 'source'
      : mode;
  function setEditorMode(next: 'source' | 'preview' | 'split', persist: boolean): void {
    mode = next;
    if (persist) {
      draftFocus.cancel();
      preferences.editorMode = next;
      updatePreferences();
    }
  }
  type EditorPage = 'welcome' | 'draft' | 'note';
  let editorPage: EditorPage = 'welcome';
  let transitioning = false;
  let booting = true;
  let busy = false;
  let noteNavigating = false;
  let lifecyclePending = false;
  let notice: Message | null = null;
  let failure: unknown = null;
  let refreshIssue: RefreshIssue | null = null;
  let lastRefreshError: RefreshIssue | null = null;
  const statusRefresh = new StatusRefresh((issue) => {
    refreshIssue = issue;
    if (issue?.message?.code === 'LOCAL_STORAGE_FAILED') lastRefreshError = issue;
  });
  let settings = false;
  let settingsTab: Category = 'appearance';
  let settingsNav: SettingsNav;
  let settingsBody: HTMLElement;
  let storageOverview: StorageOverview;
  let settingsNavigation = 0;
  let failedRestart = false;
  let gear: HTMLButtonElement;
  let devicesRequested = false;
  let fromSettingsSearch = false;
  $: zh = language === 'zh-CN';
  $: prompt = updatePrompt($updateStatus);
  $: updateTitle = zh ? '重启并更新' : 'Restart and update';
  $: gearLabel =
    prompt === 'badge' ? (zh ? '设置 · 有可用更新' : 'Settings · Update available') : t('settings');
  let startupInteraction = false;
  let startupRestorePending = true;
  function touchStartup() {
    if (startupRestorePending) startupInteraction = true;
  }
  async function restoreUpdatedNote() {
    const initial = state?.profile.id;
    const current = () =>
      !!initial &&
      state?.profile.id === initial &&
      editorPage === 'welcome' &&
      !editor.unsaved &&
      !noteNavigating &&
      !state?.sync.bootstrap &&
      !busy &&
      !lifecyclePending &&
      !activeMismatch &&
      !transitioning &&
      !startupInteraction &&
      !editorDisposed &&
      !trash &&
      !query &&
      !modalDepth;
    try {
      const target = await native<{ profile_id: string; note_id: string } | null>(
        'take_update_return',
      );
      if (
        !target ||
        !current() ||
        initial !== target.profile_id ||
        !target.note_id ||
        state?.redirects?.[target.note_id]
      )
        return;
      const note = await call<Note>({ action: 'get', profile_id: initial, id: target.note_id });
      if (
        !current() ||
        note.deleted ||
        note.id !== target.note_id ||
        note.redirected_from ||
        state?.redirects?.[target.note_id]
      )
        return;
      if (await editor.open(note, current)) {
        enterNote();
        documentKey++;
      }
    } catch {
      // A one-use navigation hint never gates normal startup or access to local notes.
    } finally {
      startupRestorePending = false;
    }
  }
  function returnFocus() {
    if (!settings && document.activeElement === document.body) gear?.focus({ preventScroll: true });
  }
  function updateFocus(node: HTMLElement) {
    return {
      destroy() {
        if (node.contains(document.activeElement)) void tick().then(returnFocus);
      },
    };
  }
  let sourceView: EditorView | undefined;
  let openLint: (() => void) | undefined;
  let authMode: 'login' | 'register' = 'login';
  let authVisible = false;
  let reauthProfile: Profile | null = null;
  $: hasSavedAccounts = state?.profiles.some((profile) => profile.kind === 'account') ?? false;
  $: showAuthForm = authVisible || (!!state && !hasSavedAccounts && state.profile.kind === 'local');
  function openAuthForm(reauth = false): void {
    reauthProfile = reauth && state?.profile.kind === 'account' ? { ...state.profile } : null;
    authMode = 'login';
    serverUrl = reauthProfile?.server_url ?? addServerDraft;
    username = reauthProfile?.username ?? '';
    password = '';
    invite = '';
    authVisible = true;
  }
  function closeAuthForm(): void {
    authVisible = false;
    reauthProfile = null;
    username = '';
    serverUrl = addServerDraft;
    password = '';
    invite = '';
  }

  let addServerDraft = DEFAULT_SERVER_URL;
  let serverUrl = addServerDraft;
  let username = '';
  let password = '';
  let invite = '';
  let deviceName = createTranslator(resolveLanguage(preferences.language, systemLanguage))(
    'desktopDevice',
    { platform: /Windows/i.test(navigator.userAgent) ? 'Windows' : 'Linux' },
  );
  let devices: Device[] = [];
  let forgetting: string | null = null;
  let forgetError: unknown = null;
  let deviceActionEpoch = 0;
  let devicesLoading = false;
  let devicesRefreshing = false;
  let devicesError: unknown = null;
  let devicesStale = false;
  let devicesSession = 0;
  let revoking: string | null = null;
  let revokeError: unknown = null;
  let showImport = false;
  let pendingBootstrapImport = false;
  let importSource = 'local';
  let imageCopy: {
    source: string;
    profile: string;
    anchor: string;
    ids: string[];
    missing: number;
  } | null = null;
  let documentKey = 0;
  let activeMismatch = false;
  let latestState: AppState | null = null;
  let requestCounter = 0;
  const processedRedirects = new Set<string>();
  let pendingRedirect: { profile: string; source: string; target: string } | null = null;
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let poll: ReturnType<typeof setInterval> | undefined;
  let polling = false;
  let scheduledBackupTimer: ReturnType<typeof setInterval> | undefined;
  let checkingScheduledBackup = false;

  async function checkScheduledBackup(): Promise<void> {
    if (
      checkingScheduledBackup ||
      busy ||
      lifecyclePending ||
      transitioning ||
      noteNavigating ||
      editor.composing
    )
      return;
    checkingScheduledBackup = true;
    try {
      if (!(await native<boolean>('scheduled_backup_ready'))) return;
      await editor.flush();
      if (
        editor.unsaved ||
        editor.composing ||
        busy ||
        lifecyclePending ||
        transitioning ||
        noteNavigating
      )
        return;
      await native('run_next_backup_schedule');
    } catch {
      // The settings card reports the worker's individual attempt.
    } finally {
      checkingScheduledBackup = false;
    }
  }
  let unlisteners: UnlistenFn[] = [];
  let editorFocused = false;
  let modalDepth = 0;
  let globalSearchOpen = false;
  let findApi: EditorFindApi | undefined;
  let outlineApi: { jump: (line: number) => void } | undefined;
  let reanchoring = false;
  let pendingReanchor = false;
  let reanchorTimer: ReturnType<typeof setTimeout> | undefined;
  let pendingFindQuery: string | null = null;
  let editor = new EditorSession(
    call,
    () => {
      editor = editor;
    },
    () => {
      // Only a successful local save can rebind an unsaved panel. An arbitrary
      // remote generation (even one with equal text) still requires review.
      const target = shareTarget;
      const snapshot = target?.snapshot;
      const saved = editor.note;
      if (
        target &&
        snapshot?.unsaved &&
        saved &&
        (!target.note || target.note.id === saved.id) &&
        snapshot.document === documentKey &&
        snapshot.inputRevision === editor.inputRevision &&
        snapshot.source === saved.content &&
        saved.content === editor.content &&
        target.profile === state?.profile.id &&
        target.session === (state.share_session ?? '') &&
        snapshot.selection === state.attachments?.selection_revision
      ) {
        shareTarget = {
          ...target,
          note: saved,
          snapshot: {
            ...snapshot,
            unsaved: false,
            prepare: nativeCopy(target.profile, saved, snapshot.source),
          },
        };
      }
      void refreshNotes().catch(() => {});
    },
  );

  type ImageInsertResult = { note: Note; may_shift_color: boolean };
  type ImageReceipt = { committed: boolean; note?: Note | null; may_shift_color?: boolean };
  let imageFrame: ImageFrame | null = null;
  let openedImageKey = '';
  let imageInFlight = false;
  const frames = new NativeFrames(
    {
      page: () => native<string>('preview_page'),
      selection: async (profileId) =>
        (
          await call<{ selection_revision: string }>({
            action: 'attachment_editor_anchor',
            profile_id: profileId,
          })
        ).selection_revision,
      prepare: (page, serial, requestJson) =>
        native('prepare_local_images', { page, serial, requestJson }),
    },
    (frame) => (imageFrame = frame),
  );

  const previewState = new PreviewState();
  $: previewSnapshot = previewState.capture({
    source: editor.content,
    profileId: state?.profile.id ?? 'local',
    documentKey,
    noteId: editor.note?.id ?? null,
  });
  // A save receipt can invalidate the editor without changing its text. Keep
  // the expensive derivations downstream of primitive, stable inputs.
  $: countedText = editor.content;
  $: characters = characterCount(countedText);
  let highlightTimer: ReturnType<typeof setTimeout> | undefined;
  let highlightRequest = 0;
  let taskLayout: {
    profileId: string;
    documentKey: number;
    noteId: string;
    generation: string;
    source: string;
    before: string;
    scrollVersion: string;
    attachmentRevision: string | undefined;
    selectionRevision: string | undefined;
    imageKey: string;
  } | null = null;
  $: activeTaskLayout =
    taskLayout?.documentKey === documentKey &&
    taskLayout.profileId === state?.profile.id &&
    taskLayout.noteId === editor.note?.id &&
    taskLayout.generation === editor.note?.generation &&
    taskLayout.source === editor.content
      ? taskLayout
      : null;
  let painted: PreviewSnapshot | null = null;
  const rendering = previewQueue<PreviewSnapshot>((snapshot) => (painted = snapshot));
  $: rendering.submit(
    previewSnapshot,
    JSON.stringify([documentKey, previewSnapshot.profileId, effectiveMode]),
    editor.composing,
    effectiveMode === 'preview' ||
      !!activeTaskLayout ||
      !previewSnapshot.source ||
      (effectiveMode === 'source' &&
        (!preferences.outlineVisible || !isLargeNote(previewSnapshot.source))),
  );
  // submit may publish synchronously at composition end. Derive the key and
  // revoke obsolete grants after that publication, before rendering this pass.
  $: imageKey =
    effectiveMode !== 'source' &&
    !activeMismatch &&
    state &&
    editor.note &&
    painted &&
    painted.profileId === state.profile.id &&
    painted.documentKey === documentKey &&
    painted.noteId === editor.note.id &&
    editor.note.content === painted.source &&
    painted.source.includes('![')
      ? previewFrameKey(
          painted.version,
          state.profile.id,
          editor.note.generation,
          state.attachments?.selection_revision ?? '0',
          state.attachments?.revision ?? '0',
          openedImageKey,
        )
      : '';
  $: preserveImageFrame =
    activeTaskLayout?.attachmentRevision === state?.attachments?.revision &&
    activeTaskLayout?.selectionRevision === state?.attachments?.selection_revision
      ? activeTaskLayout?.imageKey
      : undefined;
  $: frames.request(
    imageKey && state && editor.note
      ? {
          key: imageKey,
          profileId: state.profile.id,
          noteId: editor.note.id,
          generation: editor.note.generation,
          selection: state.attachments?.selection_revision,
          carryFrom: preserveImageFrame,
        }
      : null,
  );
  $: currentProfile = previewSnapshot.profileId;
  const imageLayouts = new ImageLayouts();
  $: validImages = frameForPreview(imageFrame, painted?.version, imageKey, preserveImageFrame);
  // Separate the identity of decoded occurrences from temporary read grants.
  // Neither a draft nor a queued projection can authorize new reads.
  $: imageScope =
    effectiveMode !== 'source' &&
    !activeMismatch &&
    state &&
    editor.note &&
    painted &&
    painted.profileId === state.profile.id &&
    painted.documentKey === documentKey &&
    painted.noteId === editor.note.id &&
    !editor.generationConflict &&
    !['pending', 'purged'].includes(editor.note.purge_state ?? '')
      ? JSON.stringify([
          documentKey,
          state.profile.id,
          editor.note.id,
          editor.note.deleted,
          state.profile.read_only,
          state.attachments?.selection_revision,
          // The open viewer pins its revision until dismissal (previewFrameKey).
          imageKey && imageKey === openedImageKey
            ? imageKey.slice(imageKey.lastIndexOf(':') + 1)
            : state.attachments?.revision,
        ])
      : '';
  $: imageLayout = imageLayouts.project(
    imageScope,
    painted?.source ?? '',
    validImages?.key === imageKey ? validImages : null,
  );
  $: matchingImages = !!imageLayout && imageLayouts.matches(previewSnapshot.source);
  $: scrollVersion = activeTaskLayout?.scrollVersion ?? previewSnapshot.version;
  let highlighted: { source: string; result: CodeHighlights } | undefined;
  $: highlightSource = previewSnapshot.source.replace(/\r\n?/g, '\n');
  $: scheduleHighlight(highlightSource, editor.composing);
  $: codeHighlights = highlighted?.source === highlightSource ? highlighted.result : undefined;
  // The renderer may lag input. Never pass grants or task offsets across
  // snapshots, or render the previous account while waiting for the queue.
  let displayed: DisplayedDocument | null = null;
  const projection = new ProjectionController((frame) => (displayed = frame));
  $: ticket = projection.submit(
    JSON.stringify([
      currentProfile,
      documentKey,
      effectiveMode,
      readOnly,
      activeMismatch,
      state?.attachments?.selection_revision,
    ]),
    !painted ||
      painted.documentKey !== documentKey ||
      painted.profileId !== currentProfile ||
      (!preferences.outlineVisible && effectiveMode === 'source')
      ? null
      : {
          source: painted.source,
          version: painted.version,
          interactive: !readOnly,
          language,
          preview: effectiveMode !== 'source',
          outline: preferences.outlineVisible,
          highlights: highlighted?.source === painted.source ? highlighted.result : undefined,
          images: imageLayout?.nodes,
          status: imageLayout ? 'ready' : (validImages?.status ?? 'preparing'),
        },
  );
  $: preview = displayed?.markup ?? '';
  $: outline = displayed?.headings ?? [];
  $: freshPreview =
    !editor.composing &&
    displayed?.ticket === ticket &&
    painted?.version === previewSnapshot.version;

  function scheduleHighlight(source: string, composing: boolean): void {
    clearTimeout(highlightTimer);
    const request = ++highlightRequest;
    if (composing) return;
    if (!source.includes('```') && !source.includes('~~~')) return;
    // Optional code coloring is skipped for large notes (D1: 128 KiB UTF-8, matching
    // the core shared highlight cap) so we never ship a full body over the bridge for
    // decoration the core would refuse. The body, save cadence and find stay intact.
    if (isLargeNote(source)) return;
    highlightTimer = setTimeout(async () => {
      try {
        const result = await call<CodeHighlights>({ action: 'highlight_code', source });
        if (request === highlightRequest && (result.blocks.length || result.source_spans.length))
          highlighted = { source, result };
      } catch {
        // Markdown remains available if optional coloring fails.
      }
    }, 120);
  }
  $: bootstrapInfo = state?.sync.bootstrap;
  $: bootstrapLabel = bootstrapInfo
    ? bootstrapInfo.mode === 'legacy_pull' && bootstrapInfo.phase === 'catching_up'
      ? t('bootstrapLegacy')
      : t(
          (
            {
              preparing: 'bootstrapPreparing',
              downloading: 'bootstrapDownloading',
              catching_up: 'bootstrapCatchingUp',
              retry_wait: 'bootstrapRetryWait',
              paused: 'bootstrapPaused',
              failed: 'bootstrapFailed',
            } as const
          )[bootstrapInfo.phase],
        )
    : '';
  $: syncLabel = bootstrapInfo
    ? t('bootstrapTitle')
    : state
      ? {
          local: t('localOnly'),
          pending: t('pending', { count: state.sync.pending }),
          syncing: t('syncing'),
          synced: refreshIssue ? t('refreshDelayed') : t('synced'),
          offline: t('offline'),
          auth_required: t('authRequired'),
          recovery_required: t('recoveryRequired'),
          error: t('syncFailed'),
        }[state.sync.state]
      : t('opening');
  $: syncSummaryLabel = bootstrapInfo
    ? t('bootstrapTitle')
    : state
      ? refreshIssue && ['local', 'pending', 'syncing', 'synced'].includes(state.sync.state)
        ? t('refreshDelayed')
        : ['pending', 'syncing', 'synced'].includes(state.sync.state)
          ? t('cloudStatus')
          : state.sync.state === 'local'
            ? t('localOnly')
            : syncLabel
      : t('opening');
  $: readOnly =
    (noteNavigating && !editor.composing) ||
    (busy && !editor.composing) ||
    editor.inputLocked ||
    imageInFlight ||
    (lifecyclePending && !editor.composing) ||
    !!editor.note?.deleted ||
    !!state?.profile.read_only ||
    (activeMismatch && !editor.composing);
  $: currentNoteId = editor.note?.id;
  $: title =
    editor.note && editor.note.content === editor.content
      ? editor.note.title
      : draftTitle(editor.content, t('untitled'));

  function time(value: string | null, locale = language, zone = preferences.timeZone): string {
    return formatTime(value, locale, zone, t('noRecord'));
  }
  let helpPointerOrigin = false;
  function closeMenus(except?: Node, restoreFocus = false): void {
    document.querySelectorAll<HTMLDetailsElement>('details[data-menu][open]').forEach((menu) => {
      if (!except || !menu.contains(except)) {
        const focused = menu.contains(document.activeElement);
        menu.open = false;
        if (restoreFocus && focused) menu.querySelector('summary')?.focus();
      }
    });
  }
  function menuAction(event: MouseEvent, work: () => void | Promise<void>): void {
    const menu = (event.currentTarget as HTMLElement).closest('details');
    if (menu) {
      menu.open = false;
      menu.querySelector('summary')?.focus();
    }
    void run(async () => {
      await work();
    });
  }
  $: saveLabel = t(
    editorPage === 'welcome'
      ? 'welcomeStatus'
      : editor.error
        ? 'saveFailed'
        : editor.saving || editor.unsaved || editor.composing
          ? 'saving'
          : editor.note
            ? 'saved'
            : 'blankDraft',
  );
  $: saveShortLabel = t(
    editorPage === 'welcome'
      ? 'welcomeStatus'
      : editor.error
        ? 'saveFailed'
        : editor.note
          ? 'localStatus'
          : 'draftShort',
  );

  function notify(key: MessageKey, args?: MessageArgs): void {
    notice = { key, args };
    failure = null;
  }

  async function run(work: () => Promise<void>): Promise<void> {
    if (busy || lifecyclePending) return;
    sections.cancel();
    draftFocus.cancel();
    noteNavigation.cancel();
    busy = true;
    failure = null;
    try {
      await work();
    } catch (error) {
      failure = error;
    } finally {
      busy = false;
    }
  }
  async function refreshNotes(refresh?: RefreshRequest): Promise<boolean> {
    if (!state) return false;
    const profileId = state.profile.id;
    const request = ++requestCounter;
    let readingNote: string | undefined;
    const current = () =>
      request === requestCounter &&
      state?.profile.id === profileId &&
      (!refresh ||
        (refresh.current() && (readingNote === undefined || readingNote === editor.note?.id)));
    if (state.sync.bootstrap) {
      notes = [];
      return true;
    }
    try {
      if (refresh) refresh.operation = 'readList';
      const next = await call<Note[]>({
        action: 'list',
        profile_id: profileId,
        query,
        deleted: trash,
      });
      if (!current()) return false;
      // Commit the list only once the active note (possibly filtered out) is also available.
      let selected = next.find((note) => note.id === editor.note?.id);
      if (editor.note && !selected) {
        if (refresh) refresh.operation = 'readNote';
        readingNote = editor.note.id;
        selected = await call<Note>({
          action: 'get',
          profile_id: profileId,
          id: readingNote,
        });
        if (!current()) return false;
      }
      if (!sameNoteList(notes, next)) notes = next;
      if (selection.size) {
        const present = new Set(next.map((note) => note.id));
        const retained = [...selection].filter((id) => present.has(id));
        if (retained.length !== selection.size) selection = new Set(retained);
      }
      if (selected) editor.acceptRemote(selected);
      return true;
    } catch (error) {
      if (!current()) return false;
      throw error;
    }
  }
  function refreshState(force = false): Promise<void> {
    return statusRefresh.run(force, readState);
  }
  async function readState(request: RefreshRequest): Promise<boolean> {
    const next = await call<AppState>({ action: 'state' });
    if (!request.current()) return false;
    if (
      state &&
      (next.profile.id !== state.profile.id ||
        next.attachments?.selection_revision !== state.attachments?.selection_revision)
    ) {
      sections.cancel();
      anchors.clear();
      retrySection = null;
      noteNavigation.cancel();
    }
    if (state && next.profile.id !== state.profile.id) {
      invalidateDevices();
      if (editor.unsaved || editor.saving || editor.composing || editor.error) {
        latestState = next;
        activeMismatch = true;
        failure = new LocalizedError('profileChanged');
        return false;
      }
      if (!(await editor.open(null, request.current))) return false;
      enterWelcome();
      documentKey++;
      clearListActions();
      clearUndo();
      pendingMarkdown = null;
      trash = false;
      query = '';
    }
    const changed =
      request.reloadList ||
      !state ||
      next.profile.id !== state.profile.id ||
      next.event_seq !== state.event_seq;
    const bootstrapCompleted =
      state?.profile.id === next.profile.id && !!state.sync.bootstrap && !next.sync.bootstrap;
    // A failed first list read must not consume the deferred import prompt.
    if (state?.profile.id !== next.profile.id || next.sync.bootstrap)
      pendingBootstrapImport = false;
    else if (bootstrapCompleted) pendingBootstrapImport = true;
    if (state?.profile.id === next.profile.id && state?.share_session !== next.share_session)
      invalidateDevices();
    if (state?.profile.id !== next.profile.id) {
      notes = [];
      invalidateDevices();
      clearListActions();
      clearUndo();
      pendingMarkdown = null;
    }
    if (changed || bootstrapCompleted) request.requireList();
    state = next;
    editor.profileId = next.profile.id;
    activeMismatch = false;
    for (const [source, target] of Object.entries(next.redirects ?? {})) {
      const key = `${next.profile.id}:${source}:${target}`;
      if (processedRedirects.has(key)) continue;
      processedRedirects.add(key);
      if (editor.note?.id === source)
        pendingRedirect = { profile: next.profile.id, source, target };
    }
    if (pendingRedirect && !noteNavigating) {
      const redirect = pendingRedirect;
      if (redirect.profile !== next.profile.id || editor.note?.id !== redirect.source)
        pendingRedirect = null;
      else if (!editor.unsaved && !editor.saving && !editor.composing && !editor.error) {
        request.operation = 'readNote';
        const target = await call<Note>({
          action: 'get',
          profile_id: redirect.profile,
          id: redirect.target,
        });
        if (!request.current()) return false;
        // Input typed while this read was in flight is kept; retry migration on the next poll.
        if (
          !editor.unsaved &&
          !editor.saving &&
          !editor.composing &&
          !editor.error &&
          editor.note?.id === redirect.source
        ) {
          if (!(await editor.open(target, request.current))) return false;
          enterNote();
          documentKey++;
          pendingRedirect = null;
          notice = { key: 'conflictOpened' };
        }
      }
    }
    if ((changed || bootstrapCompleted) && !(await refreshNotes(request))) return false;
    if (!request.current()) return false;
    if (pendingBootstrapImport) {
      pendingBootstrapImport = false;
      if (next.local_import_count > 0) {
        closeSettings();
        showImport = true;
      }
    }
    return true;
  }
  const noteNavigation = new NoteNavigation({
    prepare: () => editor.flush(),
    read: ({ profile, id }) => call<Note>({ action: 'get', profile_id: profile, id }),
    current: (target) =>
      state?.profile.id === target.profile &&
      documentKey === target.document &&
      !busy &&
      !lifecyclePending &&
      !activeMismatch &&
      !transitioning,
    commit: async (fresh, current) => {
      if (await editor.open(fresh, current)) {
        pendingRedirect = null;
        enterNote();
        documentKey++;
        notice = null;
      }
    },
    busy: (active) => {
      noteNavigating = active;
    },
    failed: (error) => {
      failure = error;
    },
  });
  async function selectNote(note: Note): Promise<void> {
    sections.cancel();
    if (busy || lifecyclePending || transitioning || activeMismatch || !state || imageInFlight)
      return;
    draftFocus.cancel();
    if (editor.note?.id === note.id && !noteNavigating) return;
    await noteNavigation.open({ profile: state.profile.id, id: note.id, document: documentKey });
  }
  const editorWindowForeground = () =>
    document.visibilityState === 'visible' && document.hasFocus();
  const draftFocus = new DraftFocus(editorWindowForeground);
  let draftFocusOrigin: Element | null = null;
  function canCreateDraft(): boolean {
    return (
      !!state &&
      !booting &&
      !state.sync.bootstrap &&
      !state.profile.read_only &&
      !activeMismatch &&
      !transitioning &&
      !busy &&
      !lifecyclePending &&
      !editor.inputLocked &&
      !imageInFlight &&
      !editorDisposed &&
      modalDepth === 0 &&
      !globalSearchOpen &&
      !shareTarget
    );
  }
  async function activateTrayDraft(activation: number, current: () => boolean): Promise<boolean> {
    // Restoring WebView2 and moving focus in the same turn detaches its IME candidate window.
    await new Promise<void>((resolve) => setTimeout(resolve, 80));
    if (!current()) return false;
    const active = await native<boolean>('activate_draft_window', { activation }).catch(
      () => false,
    );
    if (active) draftFocus.activated(activation);
    return active;
  }
  async function newNote(activation?: number): Promise<void> {
    if (!canCreateDraft()) return;
    sections.cancel();
    noteNavigation.cancel();
    const request = draftFocus.begin(activation);
    draftFocusOrigin = document.activeElement;
    const original = documentKey;
    const profile = state!.profile.id;
    const sameSpace = () => canCreateDraft() && state?.profile.id === profile;
    const current = () => request.current() && sameSpace() && documentKey === original;
    if (activation !== undefined) {
      if (runtime?.linux) {
        const expires = performance.now() + trayRestoreTimeoutMs;
        const ownsWindow = () => performance.now() < expires && current();
        const active = activateTrayDraft(activation, ownsWindow);
        if (!(await waitForTrayPaint(active, ownsWindow, editorWindowForeground))) {
          if (request.current()) draftFocus.cancel();
          return;
        }
      } else {
        // Windows may already have mounted the draft when native activation arrives.
        void activateTrayDraft(activation, () => request.current() && sameSpace());
      }
    }
    try {
      if (!(await editor.open(null, current))) return;
      clearListActions();
      enterDraft();
      const draft = ++documentKey;
      setEditorMode('source', false);
      trash = false;
      query = '';
      notice = null;
      failure = null;
      // A slow list read must never block the first keystroke.
      void refreshNotes().catch((error) => {
        if (state?.profile.id === profile && documentKey === draft) failure = error;
      });
      await tick();
      request.rendered(() => {
        if (
          sameSpace() &&
          documentKey === draft &&
          !editor.note &&
          !editor.content &&
          mode === 'source' &&
          sourceView &&
          !sourceView.state.readOnly
        )
          sourceView.focus();
      });
    } catch (error) {
      if (request.current()) {
        draftFocus.cancel();
        failure = error;
      }
    }
  }
  async function changeSection(deleted: boolean): Promise<void> {
    if (!listVisible) setListVisible(true);
    sections.cancel();
    if (
      deleted === trash ||
      !state ||
      busy ||
      lifecyclePending ||
      transitioning ||
      activeMismatch ||
      imageInFlight ||
      state.sync.bootstrap
    )
      return;
    draftFocus.cancel();
    noteNavigation.cancel();
    const profile = state.profile.id;
    const selectionRevision = state.attachments?.selection_revision;
    const document = documentKey;
    retrySection = null;
    failure = null;
    await sections.start(
      async (signal) => {
        const current = () =>
          !signal.aborted &&
          !activeMismatch &&
          !lifecyclePending &&
          !transitioning &&
          !busy &&
          !imageInFlight &&
          !state?.sync.bootstrap &&
          state?.profile.id === profile &&
          state.attachments?.selection_revision === selectionRevision &&
          documentKey === document &&
          trash !== deleted;
        await editor.flush();
        if (!current()) return;
        // Read separately from refreshNotes so failure cannot discard the
        // original editor, query, selection or pending save.
        const revision = state?.event_seq;
        const next = await call<Note[]>({
          action: 'list',
          profile_id: profile,
          query: '',
          deleted,
        });
        if (!current()) return;
        const ready = () => current() && !editor.composing && !editor.unsaved && !editor.error;
        if (!(await editor.open(null, ready))) return;
        clearTimeout(searchTimer);
        requestCounter++;
        anchors.capture(notesList, trash, query);
        trash = deleted;
        query = '';
        notes = next;
        enterWelcome();
        const committed = ++documentKey;
        await tick();
        if (committed !== documentKey || signal.aborted || state?.profile.id !== profile) return;
        anchors.restore(notesList, deleted);
        // A sync may have completed while the destination was being read.
        if (revision !== state.event_seq) await refreshNotes();
      },
      (error) => {
        if (state?.profile.id !== profile || documentKey !== document) return;
        failure = error;
        retrySection = { target: deleted, error };
      },
    );
  }
  let leaveImages: {
    profile: string;
    count: number;
    continueLeaving: () => Promise<unknown>;
  } | null = null;

  async function confirmLeaveImages(continueLeaving: () => Promise<unknown>): Promise<boolean> {
    const profile = state?.profile;
    if (profile?.kind !== 'account') return true;
    const current = await call<typeof state>({ action: 'state' });
    if (current?.profile.id !== profile.id || state?.profile.id !== profile.id) return false;
    const count = current.attachments?.local_only ?? 0;
    if (count === 0) return true;
    leaveImages = { profile: profile.id, count, continueLeaving };
    return false;
  }

  async function resolveLeaveImages(exportFirst: boolean): Promise<void> {
    const confirmation = leaveImages;
    leaveImages = null;
    if (!confirmation || state?.profile.id !== confirmation.profile) return;
    if (exportFirst) {
      const path = await native<string | null>('export_notes', {
        profileId: confirmation.profile,
        includeDeleted: true,
        deletedOnly: false,
      });
      if (path) notify('exported', { path });
    } else {
      await confirmation.continueLeaving();
    }
  }

  async function switchProfile(
    id: string,
    confirmed = false,
    resume = (): Promise<unknown> => switchProfile(id, true),
  ): Promise<boolean> {
    setListVisible(true);
    if (state?.profile.id === id) return true;
    await editor.flush();
    if (!confirmed && !(await confirmLeaveImages(resume))) return false;
    statusRefresh.invalidate();
    await call({ action: 'switch', profile_id: id });
    await editor.open(null);
    enterWelcome();
    documentKey++;
    query = '';
    trash = false;
    clearListActions();
    clearUndo();
    pendingMarkdown = null;
    invalidateDevices();
    state = null;
    await refreshState(true);
    notify('profileSwitched');
    return (state as AppState | null)?.profile.id === id;
  }
  async function authenticate(): Promise<void> {
    const submittedMode = authMode;
    if (reauthProfile && state?.profile.id !== reauthProfile.id)
      throw new LocalizedError('authSpaceChanged');
    let url: URL;
    try {
      url = new URL(serverUrl);
    } catch {
      throw new LocalizedError('invalidServer');
    }
    if (
      (url.protocol !== 'https:' && !(runtime?.debug_http && url.protocol === 'http:')) ||
      url.username ||
      url.password ||
      url.search ||
      url.hash
    )
      throw new LocalizedError('invalidServer');
    if (!/^[a-z0-9][a-z0-9_-]{2,31}$/.test(username)) throw new LocalizedError('invalidUsername');
    if ([...password].length < 12 || [...password].length > 128)
      throw new LocalizedError('invalidPassword');
    if (!deviceName.trim() || [...deviceName].length > 128)
      throw new LocalizedError('invalidDevice');
    if (authMode === 'register' && !invite.trim()) throw new LocalizedError('missingInvite');
    await editor.flush();
    statusRefresh.invalidate();
    try {
      const result = await call<{ import_count: number; profile: Profile }>({
        action: submittedMode,
        server_url: serverUrl,
        username,
        password,
        invite_code: invite,
        device_name: deviceName,
      });
      await editor.open(null);
      enterWelcome();
      documentKey++;
      clearListActions();
      clearUndo();
      pendingMarkdown = null;
      invalidateDevices();
      state = null;
      query = '';
      trash = false;
      await refreshState(true);
      if (!authenticationAccepted(result.profile?.id, state))
        throw new LocalizedError('authSpaceChanged');
      closeAuthForm();
      settings = result.import_count === 0;
      settingsTab = 'accounts';
      showImport = result.import_count > 0;
      notify(submittedMode === 'register' ? 'registered' : 'signedIn');
    } finally {
      password = '';
      invite = '';
    }
  }
  async function importNotes(source = 'local'): Promise<void> {
    await editor.flush();
    const profile = state!.profile.id;
    const { selection_revision } = await call<{ selection_revision: string }>({
      action: 'attachment_editor_anchor',
      profile_id: profile,
    });
    const result = await call<{
      imported: number;
      blocked: Array<{ id: string; digests: string[] }>;
    }>({
      action: 'import',
      profile_id: profile,
      selection_revision,
      source_profile_id: source,
    });
    showImport = false;
    await refreshState(true);
    notify('imported', { count: result.imported });
    if (result.blocked.length && state?.profile.id === profile) {
      imageCopy = {
        source,
        profile,
        anchor: selection_revision,
        ids: result.blocked.map((note) => note.id),
        missing: new Set(result.blocked.flatMap((note) => note.digests)).size,
      };
    }
  }
  async function copyBlockedText(): Promise<void> {
    const pending = imageCopy;
    if (!pending) return;
    const result = await call<{ imported: number }>({
      action: 'import',
      profile_id: pending.profile,
      selection_revision: pending.anchor,
      source_profile_id: pending.source,
      ids: pending.ids,
      attachments: 'text',
    });
    imageCopy = null;
    await refreshState(true);
    notify('imported', { count: result.imported });
  }
  async function logout(confirmed = false, profile = state?.profile.id): Promise<void> {
    await editor.flush();
    if (!profile || profile !== state?.profile.id) return;
    if (!confirmed && !(await confirmLeaveImages(() => logout(true, profile)))) return;
    statusRefresh.invalidate();
    const result = await call<{ remote_revoked: boolean }>({
      action: 'logout',
      profile_id: profile,
    });
    await editor.open(null);
    enterWelcome();
    documentKey++;
    clearListActions();
    clearUndo();
    pendingMarkdown = null;
    state = null;
    query = '';
    trash = false;
    invalidateDevices();
    await refreshState(true);
    notify(result.remote_revoked ? 'loggedOut' : 'loggedOutOffline');
  }
  async function bootstrapControl(cancel: boolean): Promise<void> {
    if (!state?.sync.bootstrap) return;
    const profileId = state.profile.id;
    if (cancel) {
      const result = await call<{ canceled: boolean }>({
        action: 'cancel_bootstrap',
        profile_id: profileId,
      });
      if (result.canceled) await switchProfile('local');
      else await refreshState(true);
    } else {
      await call({ action: 'resume_bootstrap', profile_id: profileId });
      await refreshState(true);
    }
  }
  async function synchronize(): Promise<void> {
    await editor.flush();
    if (state?.sync.bootstrap) {
      await bootstrapControl(false);
      return;
    }
    await call({ action: 'sync' });
    await refreshState(true);
  }
  async function setDeleted(deleted: boolean): Promise<void> {
    await editor.flush();
    if (!editor.note) return;
    if (deleted) {
      await batchTrash([editor.note]);
      return;
    }
    const result = await call<Note>({
      action: 'set_deleted',
      profile_id: state!.profile.id,
      id: editor.note.id,
      expected_generation: editor.note.generation,
      deleted,
    });
    await editor.open(result);
    enterNote();
    await refreshState(true);
    notify(deleted ? 'movedToTrash' : 'restored');
  }
  const pendingTasks = new Map<string, { snapshot: PreviewSnapshot; inputRevision: number }>();
  let editorDisposed = false;

  function taskContext() {
    return {
      source: editor.content,
      profileId: state?.profile.id ?? '',
      documentKey,
      noteId: editor.note?.id ?? null,
    };
  }

  function taskBlocked(): boolean {
    return (
      !state ||
      busy ||
      readOnly ||
      lifecyclePending ||
      noteNavigating ||
      transitioning ||
      activeMismatch ||
      editorDisposed ||
      !canWriteTaskNote()
    );
  }

  function canWriteTaskNote(): boolean {
    return (
      !state?.profile.read_only &&
      !editor.note?.deleted &&
      editor.note?.purge_state !== 'purged' &&
      editor.note?.purge_state !== 'pending'
    );
  }

  async function handlePreview(event: MouseEvent): Promise<void> {
    const target = event.target;
    if (!(target instanceof Element)) return;
    if (!freshPreview) {
      event.preventDefault();
      return;
    }
    if (target.closest('[data-attachment-retry]')) {
      event.preventDefault();
      frames.retryCurrent();
      return;
    }
    const link = target.closest<HTMLAnchorElement>('a[href]');
    if (link) {
      event.preventDefault();
      await run(async () => {
        await native('open_external', { url: link.href });
      });
      return;
    }
    const task = target.closest<HTMLButtonElement>('button[data-task-line]');
    if (!task || taskBlocked()) return;
    event.preventDefault();
    if (editor.composing || sourceView?.compositionStarted) {
      notify('finishComposition');
      return;
    }
    const line = Number(task.dataset.taskLine);
    const checked = task.getAttribute('aria-checked');
    if (checked !== 'true' && checked !== 'false') return;
    const snapshot = previewSnapshot;
    if (!taskSnapshotMatches(snapshot, task.dataset.previewVersion, taskContext())) {
      notify('previewChanged');
      return;
    }
    const key = `${snapshot.documentKey}:${line}`;
    if (pendingTasks.has(key)) return;
    const job = { snapshot, inputRevision: editor.inputRevision };
    pendingTasks.set(key, job);
    task.setAttribute('aria-busy', 'true');
    task.setAttribute('aria-disabled', 'true');
    const ownsDocument = () =>
      !editorDisposed &&
      documentKey === snapshot.documentKey &&
      state?.profile.id === snapshot.profileId;
    const matches = () =>
      ownsDocument() &&
      job.inputRevision === editor.inputRevision &&
      !editor.composing &&
      !sourceView?.compositionStarted &&
      taskSnapshotMatches(job.snapshot, job.snapshot.version, taskContext());
    try {
      await editor.runPreviewTask(async (flushEdits) => {
        if (taskBlocked()) return;
        if (!matches()) throw new LocalizedError('previewChanged');
        await flushEdits();
        if (taskBlocked()) return;
        const saved = editor.note;
        const before = taskContext();
        const expected = toggledTask(before.source, line, checked === 'true');
        if (!matches() || !saved || saved.content !== before.source || expected === null)
          throw new LocalizedError('previewChanged');

        const result = await call<Note>({
          action: 'toggle_task',
          profile_id: before.profileId,
          id: saved.id,
          expected_generation: saved.generation,
          line,
        });
        if (!ownsDocument() || !canWriteTaskNote() || activeMismatch) return;
        if (
          job.inputRevision !== editor.inputRevision ||
          editor.composing ||
          sourceView?.compositionStarted
        )
          return;
        if (result.id !== saved.id || result.content !== expected || result.deleted)
          throw new LocalizedError('previewChanged');
        // A poll may have adopted this exact receipt first. Never replace
        // newer content, even if the last input arrived via another device.
        if (editor.note?.generation === saved.generation && matches()) {
          // An ASCII task marker has the same size in both states and is
          // outside fenced code. Reuse the measured layout and existing syntax
          // spans while the normal background decorations catch up.
          taskLayout = {
            profileId: before.profileId,
            documentKey,
            noteId: result.id,
            generation: result.generation,
            source: result.content,
            before: before.source,
            scrollVersion,
            attachmentRevision: state?.attachments?.revision,
            selectionRevision: state?.attachments?.selection_revision,
            imageKey,
          };
          if (highlighted?.source === before.source.replace(/\r\n?/g, '\n'))
            highlighted = { ...highlighted, source: result.content.replace(/\r\n?/g, '\n') };
          editor.acceptRemote(result);
        } else if (
          editor.note?.id !== result.id ||
          editor.note.generation !== result.generation ||
          editor.content !== result.content
        ) {
          throw new LocalizedError('previewChanged');
        }

        // A different task clicked while this write was in flight may use the
        // new generation only when this verified marker is the sole change.
        for (const queued of pendingTasks.values()) {
          if (
            queued !== job &&
            queued.inputRevision === job.inputRevision &&
            taskSnapshotMatches(queued.snapshot, queued.snapshot.version, before)
          ) {
            queued.snapshot = { ...queued.snapshot, source: result.content, noteId: result.id };
          }
        }
      });
      if (ownsDocument() && !busy && !lifecyclePending && !noteNavigating && !transitioning)
        await refreshNotes();
    } catch (error) {
      if (ownsDocument() && !busy && !lifecyclePending && !noteNavigating && !transitioning)
        failure = error;
    } finally {
      pendingTasks.delete(key);
      task.removeAttribute('aria-busy');
      task.removeAttribute('aria-disabled');
    }
  }
  async function exportNotes(): Promise<void> {
    await editor.flush();
    const path = await native<string | null>('export_notes', {
      profileId: state!.profile.id,
      includeDeleted: trash,
      deletedOnly: trash,
    });
    if (path) notify('exported', { path });
  }
  async function insertImage(
    input?: DroppedImage | (() => Promise<File>),
    dropAt?: number,
  ): Promise<void> {
    if (editorPage === 'welcome' || !state?.attachments?.insert || editor.note?.deleted) return;
    const profile_id = state.profile.id;
    if (editor.composing) throw new LocalizedError('finishComposition');
    // Keep an already-visible split view; otherwise focus the source selection.
    if (effectiveMode === 'preview') {
      setEditorMode('source', false);
      await tick();
    }
    const view = sourceView;
    if (!view || view.composing || view.state.doc.toString() !== editor.content) return;
    const { from, to } =
      dropAt === undefined ? view.state.selection.main : { from: dropAt, to: dropAt };
    const source = editor.content;
    const key = documentKey;
    const writing = editor;
    const sameDocument = () =>
      editor === writing &&
      documentKey === key &&
      state?.profile.id === profile_id &&
      sourceView === view;
    const encoder = new TextEncoder();
    const byteOffset = (offset: number) => {
      const before = source.charCodeAt(offset - 1);
      const after = source.charCodeAt(offset);
      if (before >= 0xd800 && before <= 0xdbff && after >= 0xdc00 && after <= 0xdfff) {
        throw new LocalizedError('attachmentPosition');
      }
      return encoder.encode(source.slice(0, offset)).length;
    };
    imageInFlight = true;
    try {
      await writing.finishLifecycle(async () => {
        if (!sameDocument() || writing.content !== source)
          throw new LocalizedError('profileChanged');
        const request_id = crypto.randomUUID();
        const { selection_revision } = await call<{ selection_revision: string }>({
          action: 'attachment_editor_anchor',
          profile_id,
        });
        if (!sameDocument() || writing.content !== source)
          throw new LocalizedError('profileChanged');
        const request = {
          profile_id,
          selection_revision,
          request_id,
          source,
          start: byteOffset(from),
          end: byteOffset(to),
          id: writing.note?.id,
          expected_generation: writing.note?.generation,
        };
        let result: ImageInsertResult;
        try {
          if (
            dropAt !== undefined &&
            (view.compositionStarted ||
              view.composing ||
              effectiveMode === 'preview' ||
              transitioning)
          ) {
            throw new LocalizedError('attachmentPosition');
          }
          const raw =
            input && typeof input === 'object' && 'token' in input
              ? await native<string>('insert_dropped_image', {
                  token: input.token,
                  requestJson: JSON.stringify(request),
                })
              : input
                ? await transferImageFile(
                    typeof input === 'function' ? await input() : input,
                    request,
                    () => sameDocument() && writing.content === source && !view.compositionStarted,
                    dropAt !== undefined,
                  )
                : await native<string | null>('pick_local_image', {
                    requestJson: JSON.stringify(request),
                  });
          if (raw === null) return;
          result = decodeCore<ImageInsertResult>(raw);
        } catch (error) {
          const receipt = await call<ImageReceipt>({
            action: 'local_image_receipt',
            profile_id,
            selection_revision,
            request_id,
          }).catch(() => null);
          if (!receipt?.committed || !receipt.note) throw error;
          result = { note: receipt.note, may_shift_color: !!receipt.may_shift_color };
        }
        if (
          !sameDocument() ||
          (writing.content !== source && writing.content !== result.note.content)
        ) {
          throw new LocalizedError('profileChanged');
        }
        const end = result.note.content.length - (source.length - to);
        writing.acceptSavedAttachment(result.note);
        if (
          view.state.doc.toString() === source &&
          result.note.content.slice(0, from) === source.slice(0, from) &&
          result.note.content.slice(end) === source.slice(to)
        ) {
          view.dispatch({
            changes: { from, to, insert: result.note.content.slice(from, end) },
            selection: { anchor: end },
            annotations: [Transaction.remote.of(true), isolateHistory.of('full')],
            scrollIntoView: true,
          });
        }
        enterNote();
        if (result.may_shift_color) notify('attachmentColor');
      });
    } finally {
      imageInFlight = false;
      if (sameDocument()) view.focus();
    }
  }

  async function transferImageFile(
    input: File | File[],
    request: object,
    current: () => boolean,
    dropped: boolean,
  ) {
    const files = Array.isArray(input) ? input : [input];
    const id = await native<string>('begin_image_paste', {
      sizes: files.map((file) => file.size),
      dropped,
    });
    try {
      for (const file of files) {
        for (let i = 0; i < file.size; i += 65536) {
          if (!current()) throw new LocalizedError('profileChanged');
          await native('image_paste_chunk', await file.slice(i, i + 65536).arrayBuffer(), {
            headers: { 'x-paste-id': id },
          });
        }
      }
      if (!current()) throw new LocalizedError('profileChanged');
      return await native<string>('finish_image_paste', {
        id,
        requestJson: JSON.stringify(request),
      });
    } finally {
      await native('abandon_image_paste', { id }).catch(() => {});
    }
  }

  async function exportCurrentNote(): Promise<void> {
    const content = editor.exportSnapshot();
    if (!content.trim()) return;
    const profile_id = state?.profile.id;
    const snapshot = editor.note;
    const key = documentKey;
    const path =
      profile_id && content.includes('![')
        ? await (async () => {
            const { selection_revision } = await call<{ selection_revision: string }>({
              action: 'attachment_editor_anchor',
              profile_id,
            });
            if (key !== documentKey || state?.profile.id !== profile_id)
              throw new LocalizedError('profileChanged');
            return native<string | null>('export_local_note', {
              requestJson: JSON.stringify({
                profile_id,
                selection_revision,
                id: snapshot?.id,
                expected_generation: snapshot?.generation,
                content,
              }),
            });
          })()
        : await native<string | null>('export_note', { content });
    if (path) notify('noteExported', { path });
  }
  async function rescue(andSwitch = false): Promise<void> {
    const path = await native<string | null>('rescue_text', { content: editor.content });
    if (!path) return;
    if (andSwitch && latestState) {
      editor.dispose();
      editor = new EditorSession(
        call,
        () => {
          editor = editor;
        },
        () => {
          void refreshNotes().catch(() => {});
        },
      );
      state = latestState;
      latestState = null;
      // A rescued switch has already installed the new profile before
      // readState can detect it. Never reuse rows or actions across profiles.
      notes = [];
      clearListActions();
      clearUndo();
      trash = false;
      query = '';
      editor.profileId = state.profile.id;
      activeMismatch = false;
      enterWelcome();
      documentKey++;
      await refreshState(true);
    }
    notify('rescued', { path });
  }
  async function copyBuffer(): Promise<void> {
    await navigator.clipboard.writeText(editor.content);
    notify('copied');
  }
  function closeSettings() {
    settingsNavigation++;
    settings = false;
    closeAuthForm();
  }
  async function openSettings(
    tab: Category = 'appearance',
    target?: string,
    search = false,
  ): Promise<void> {
    closeMenus();
    const navigation = ++settingsNavigation;
    if (tab === 'updates' && !search) void refreshUpdates();
    if (search && shareTarget && !shareTarget.note) shareTarget = null;
    fromSettingsSearch = search;
    settingsTab = tab;
    settings = true;
    if (
      tab === 'accounts' &&
      !search &&
      !devicesRequested &&
      state?.profile.kind === 'account' &&
      state.sync.state !== 'auth_required'
    )
      void loadDevices();
    await tick();
    if (!settings || !settingsBody || tab !== settingsTab) return;
    settingsBody.scrollTop = 0;
    if (!target) return;
    if (tab === 'storage') {
      const origin = document.activeElement;
      await storageOverview?.whenLoaded();
      await tick();
      if (
        navigation !== settingsNavigation ||
        tab !== settingsTab ||
        !settings ||
        origin !== document.activeElement
      )
        return;
    }
    if (target === 'auth' && showAuthForm) target = 'auth-form';
    let section = settingsBody.querySelector<HTMLElement>('[data-option="' + target + '"]');
    if (!section) section = settingsBody.querySelector<HTMLElement>('[data-fallback]');
    if (!section) section = settingsBody;
    for (
      let container = section.closest('details');
      container;
      container = container.parentElement?.closest('details') ?? null
    )
      container.open = true;
    const interactive = 'input:enabled, select:enabled, button:enabled, summary';
    const control = section.matches(interactive)
      ? section
      : (section.querySelector<HTMLElement>('input[type="radio"]:checked') ??
        section.querySelector<HTMLElement>(interactive));
    const focus =
      control ?? (section.matches(':disabled') ? section.parentElement : section) ?? settingsBody;
    if (!control) focus.tabIndex = -1;
    focus.focus({ preventScroll: true });
    focus.scrollIntoView({ block: 'center' });
  }
  async function loadDevices(force = false): Promise<void> {
    if (!state?.profile || state.profile.kind !== 'account') return;
    // Coalesce button-triggered refreshes; a post-revoke refresh forces through.
    if (!force && (devicesLoading || devicesRefreshing)) return;
    const profileId = state.profile.id;
    devicesRequested = true;
    const session = ++devicesSession;
    if (devices.length === 0) devicesLoading = true;
    else devicesRefreshing = true;
    try {
      const next = await call<Device[]>({ action: 'devices', profile_id: profileId });
      if (receiptIsCurrent(session, devicesSession, profileId, state?.profile.id)) {
        devices = next;
        devicesError = null;
        devicesStale = false;
        revokeError = null;
      }
    } catch (error) {
      if (receiptIsCurrent(session, devicesSession, profileId, state?.profile.id)) {
        devicesError = error;
        devicesStale = devices.length > 0;
      }
    } finally {
      if (session === devicesSession) {
        devicesLoading = false;
        devicesRefreshing = false;
      }
    }
  }
  function invalidateDevices(): void {
    closeAuthForm();
    devicesRequested = false;
    deviceActionEpoch++;
    forgetting = null;
    forgetError = null;
    devicesSession++;
    devices = [];
    devicesError = null;
    devicesStale = false;
    devicesLoading = false;
    devicesRefreshing = false;
    revoking = null;
    revokeError = null;
  }
  async function installUpdate(): Promise<void> {
    const approved = $updateStatus?.candidate;
    if (
      !approved ||
      !readyForInstall($updateStatus) ||
      busy ||
      lifecyclePending ||
      booting ||
      imageInFlight ||
      transitioning ||
      activeMismatch ||
      preferenceTransfer
    )
      return;
    const { version, sha256 } = approved;
    await runUpdateCommand(async () => {
      busy = true;
      failedRestart = false;
      $installingUpdate = true;
      $updateFeedback = '';
      sections.cancel();
      noteNavigation.cancel();
      draftFocus.cancel();
      lifecyclePending = true;
      let attemptId: string | undefined;
      let exiting = false;
      try {
        await presentationWrites;
        attemptId = await native<string>('begin_update_install', { version, sha256 });
        await installAfterSave(editor, () => {
          const noteId =
            editorPage !== 'welcome' && editor.note && !editor.note.deleted && !pendingRedirect
              ? editor.note.id
              : null;
          return native('install_update', {
            version,
            sha256,
            attemptId,
            noteId,
            profileId: noteId ? (state?.profile.id ?? null) : null,
          });
        });
        exiting = true;
      } catch (error) {
        failedRestart = !settings;
        $updateFeedback = error instanceof Error ? error.message : String(error);
      } finally {
        if (!exiting && attemptId)
          await native('abandon_update_install', { attemptId }).catch(() => {
            $updateFeedback = 'UPDATE_INSTALL';
          });
        busy = exiting;
        lifecyclePending = exiting;
        $installingUpdate = exiting;
        if (!exiting) await refreshUpdates();
      }
    });
  }
  async function forgetDevice(device: Device): Promise<void> {
    if (
      forgetting ||
      revoking ||
      !device.can_remove ||
      !device.revoked_at ||
      state?.profile.kind !== 'account'
    )
      return;
    const profile = state.profile.id;
    const epoch = deviceActionEpoch;
    const current = () => epoch === deviceActionEpoch && state?.profile.id === profile;
    forgetting = device.id;
    forgetError = null;
    const navigation = settingsNavigation;
    try {
      if (!(await confirmSettingsRemoval('revoked_device'))) return;
      if (
        !current() ||
        !settings ||
        settingsTab !== 'accounts' ||
        settingsNavigation !== navigation ||
        !devices.some(
          (row) =>
            row.id === device.id && row.revoked_at === device.revoked_at && row.can_remove === true,
        )
      )
        return;
      await call({ action: 'forget_device', profile_id: profile, id: device.id });
      if (!current()) return;
      devicesSession++; // A pre-delete list response must not resurrect the row.
      devices = devices.filter((row) => row.id !== device.id);
      notify('forgetDeviceDone');
      await loadDevices(true);
    } catch (error) {
      if (current()) {
        forgetError = error;
        void loadDevices(true);
      }
    } finally {
      if (current()) forgetting = clearRevoking(forgetting, device.id);
    }
  }
  async function revoke(id: string): Promise<void> {
    if (!state?.profile || state.profile.kind !== 'account') return;
    const profileId = state.profile.id;
    const epoch = deviceActionEpoch;
    const self = devices.find((device) => device.id === id)?.current ?? false;
    revoking = id;
    revokeError = null;
    try {
      await call({ action: 'revoke_device', profile_id: profileId, id });
      if (epoch !== deviceActionEpoch || state?.profile.id !== profileId) return;
      void loadDevices(true);
      await refreshState(true);
      notify(self ? 'revokedAndRelogin' : 'revokedNotice');
    } catch (error) {
      if (epoch === deviceActionEpoch && state?.profile.id === profileId) revokeError = error;
    } finally {
      // loadDevices() advances the shared session before this finally runs, so
      // gate on the revoke id instead of the session: only clear our own flag.
      if (epoch === deviceActionEpoch) revoking = clearRevoking(revoking, id);
    }
  }
  function search(): void {
    sections.cancel();
    requestCounter++;
    clearListActions();
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      void refreshNotes().catch((error) => {
        failure = error;
      });
    }, 120);
  }
  function foreground(): void {
    draftFocus.deliver();
    if (lifecyclePending) return;
    if (!booting && document.visibilityState === 'visible') void refreshUpdates();
    void call({
      action: 'foreground',
      active: document.visibilityState === 'visible',
    }).catch(() => {});
  }
  function blur(): void {
    closeMenus();
    void editor.flush().catch((error) => {
      failure = error;
    });
    foreground();
  }
  function previewEvents(node: HTMLElement) {
    const click = (event: MouseEvent) => {
      void handlePreview(event);
    };
    node.addEventListener('click', click);
    return {
      destroy() {
        node.removeEventListener('click', click);
      },
    };
  }
  function modal(node: HTMLElement, close: () => void) {
    draftFocus.cancel();
    modalDepth++;
    const previous = document.activeElement as HTMLElement | null;
    const focusable = () =>
      [
        ...node.querySelectorAll<HTMLElement>(
          'button:enabled:not([tabindex="-1"]), input:enabled:not([type="radio"]), input[type="radio"]:checked:enabled, select:enabled, textarea:enabled, a[href], summary, [tabindex="0"]',
        ),
      ].filter(
        (element) =>
          element.getClientRects().length > 0 &&
          (element.tagName === 'SUMMARY' || !element.closest('details:not([open])')),
      );
    queueMicrotask(() => (focusable()[0] ?? node).focus());
    const keydown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
      const inSettings = node.classList.contains('settings-dialog');
      if (
        inSettings &&
        event.ctrlKey &&
        !event.shiftKey &&
        !event.altKey &&
        !event.metaKey &&
        event.key.toLowerCase() === 'k'
      ) {
        event.preventDefault();
        settingsNav?.focusSearch();
        return;
      }
      if (event.key === 'Escape' && !busy) {
        const openMenu = node.querySelector<HTMLDetailsElement>('details[data-menu][open]');
        if (openMenu) {
          event.preventDefault();
          openMenu.open = false;
          openMenu.querySelector('summary')?.focus();
          return;
        }
        if (
          document.activeElement instanceof HTMLElement &&
          document.activeElement.closest('[data-help].open')
        ) {
          event.preventDefault();
          window.dispatchEvent(new Event('djhx-esc-help'));
          return;
        }
        event.preventDefault();
        if (inSettings && shareTarget && !shareTarget.note) {
          shareTarget = null;
          void tick().then(() => document.getElementById('space-shares')?.focus());
          return;
        }
        if (inSettings && settingsNav?.clearSearch()) return;
        close();
      }
      if (event.key === 'Tab') {
        const items = focusable();
        const first = items[0];
        const last = items[items.length - 1];
        const active = document.activeElement;
        const before =
          active &&
          first &&
          !!(active.compareDocumentPosition(first) & Node.DOCUMENT_POSITION_FOLLOWING);
        const after =
          active &&
          last &&
          !!(active.compareDocumentPosition(last) & Node.DOCUMENT_POSITION_PRECEDING);
        if (event.shiftKey && (active === first || before)) {
          event.preventDefault();
          last?.focus();
        } else if (!event.shiftKey && (active === last || after)) {
          event.preventDefault();
          first?.focus();
        }
      }
    };
    node.addEventListener('keydown', keydown);
    return {
      destroy() {
        modalDepth--;
        node.removeEventListener('keydown', keydown);
        void tick().then(() => {
          if (
            previous?.isConnected &&
            previous !== document.body &&
            previous.getClientRects().length
          )
            previous.focus({ preventScroll: true });
          if (node.classList.contains('settings-dialog')) returnFocus();
        });
      },
    };
  }

  function receiveFindApi(api: EditorFindApi): void {
    findApi = api;
    if (pendingFindQuery !== null) {
      const term = pendingFindQuery;
      pendingFindQuery = null;
      api.run(term);
    }
  }
  function handleEditorFocus(): void {
    editorFocused = true;
  }
  function handleEditorBlur(): void {
    // A re-anchor blur is our own; it must not trigger a save/flush.
    if (reanchoring) return;
    editorFocused = false;
    void editor.flush().catch((error) => {
      failure = error;
    });
  }
  // After a window resize, WebView2 can stop reporting caret bounds and park the
  // IME candidate window at the screen origin (WebView2Feedback#5675). A native
  // focus round-trip rebuilds the TSF text-store association; blur is deferred
  // from focus so Chromium doesn't batch the two into a no-op.
  function reanchorEditor(): void {
    const view = sourceView;
    if (!view || reanchoring) return;
    if (editor.composing || view.compositionStarted) {
      pendingReanchor = true;
      return;
    }
    if (
      !editorFocused ||
      modalDepth > 0 ||
      !document.hasFocus() ||
      document.visibilityState !== 'visible'
    )
      return;
    reanchoring = true;
    const key = documentKey;
    view.contentDOM.blur();
    setTimeout(() => {
      if (
        sourceView === view &&
        documentKey === key &&
        modalDepth === 0 &&
        document.hasFocus() &&
        document.activeElement === document.body
      )
        view.focus();
      reanchoring = false;
      editorFocused = sourceView?.hasFocus ?? false;
    }, 50);
  }
  function jumpToHeading(heading: Heading): void {
    if (!freshPreview || !outline.includes(heading)) return;
    if (effectiveMode === 'preview') {
      document
        .querySelector(`.preview-pane [data-source-from="${heading.offset}"]`)
        ?.scrollIntoView({ block: 'start', inline: 'nearest' });
    } else {
      outlineApi?.jump(heading.line);
    }
  }
  function focusNoteList(): void {
    const target =
      document.querySelector<HTMLElement>('#note-list .note-card') ??
      document.querySelector<HTMLElement>('#note-list .search input');
    target?.focus();
  }
  function focusWelcome(): void {
    const target =
      document.querySelector<HTMLElement>('.welcome-action:not(:disabled)') ??
      document.querySelector<HTMLElement>('.welcome');
    target?.focus();
  }
  function enterWelcome(): void {
    editorPage = 'welcome';
    findApi = undefined;
    pendingFindQuery = null;
    clearListActions();
    void tick().then(focusWelcome);
  }
  function enterDraft(): void {
    editorPage = 'draft';
    pendingFindQuery = null;
  }
  function enterNote(): void {
    editorPage = 'note';
  }
  async function closeCurrentDocument(): Promise<void> {
    if (transitioning) return;
    sections.cancel();
    noteNavigation.cancel();
    transitioning = true;
    try {
      await editor.closeDocument();
      enterWelcome();
    } catch (error) {
      failure = error;
    } finally {
      transitioning = false;
    }
  }
  function closeWelcomeWindow(): void {
    if (
      editorPage !== 'welcome' ||
      modalDepth > 0 ||
      busy ||
      booting ||
      lifecyclePending ||
      transitioning
    )
      return;
    void native('request_hide').catch((error) => {
      failure = error;
    });
  }
  function openGlobalSearch(): void {
    sections.cancel();
    globalSearchOpen = true;
  }
  async function openInNoteFind(replace = false): Promise<void> {
    if (!editor.note) return;
    if (editor.note.deleted) {
      await previewFind?.open();
      return;
    }
    if (mode !== 'source') {
      setEditorMode('source', false);
      await tick();
    }
    findApi?.open(replace);
  }
  async function openGlobalSearchHit(hit: SearchHit, term: string): Promise<void> {
    await run(() => openSearchResult(hit, term));
  }
  async function openSearchResult(hit: SearchHit, term: string, confirmed = false): Promise<void> {
    if (
      state?.profile.id !== hit.profile_id &&
      !(await switchProfile(hit.profile_id, confirmed, () => openSearchResult(hit, term, true)))
    )
      return;
    await editor.flush();
    const note = await call<Note>({
      action: 'get',
      profile_id: hit.profile_id,
      id: hit.note_id,
    });
    if (!note.deleted && mode === 'preview') setEditorMode('source', false);
    await editor.open(note);
    enterNote();
    pendingFindQuery = note.deleted ? null : term;
    documentKey++;
    // A reused EditorView no longer re-registers its find API on every note.
    await tick();
    if (state?.profile.id !== hit.profile_id || editor.note?.id !== hit.note_id) return;
    if (note.deleted) await previewFind?.open(term);
    else if (findApi) receiveFindApi(findApi);
    trash = note.deleted;
    clearListActions();
    await refreshNotes();
    notice = null;
  }

  onMount(() => {
    const drops = installImageDrop(
      () =>
        !readOnly &&
        !imageInFlight &&
        !transitioning &&
        !editor.composing &&
        !sourceView?.compositionStarted &&
        state?.attachments?.insert &&
        effectiveMode !== 'preview' &&
        editorPage !== 'welcome'
          ? sourceView
          : undefined,
      (file, at, error) =>
        run(async () => {
          if (error === 'ATTACHMENT_BATCH_LIMIT') throw new LocalizedError('imageBatchLimit');
          if (error === 'ATTACHMENT_READ_FAILED') throw new LocalizedError('attachmentReadFailed');
          if (!file) throw new LocalizedError('attachmentFormat');
          await insertImage(file, at);
        }),
      () => !!runtime?.linux,
      () => documentKey,
    );
    const changedTheme = (event: MediaQueryListEvent) => {
      browserDark = event.matches;
    };
    const changedNarrow = (event: MediaQueryListEvent) => {
      narrow = event.matches;
    };
    const changedLanguage = () => {
      systemLanguage = navigator.language;
    };
    // Debounce resize to a trailing settle before re-anchoring the IME caret.
    const changedWindow = () => {
      clearTimeout(reanchorTimer);
      reanchorTimer = setTimeout(() => reanchorEditor(), 180);
    };
    void refreshSystemAppearance();
    const appearancePoll = setInterval(() => {
      if (preferences.theme === 'system') void refreshSystemAppearance();
    }, 2000);
    colorScheme.addEventListener('change', changedTheme);
    narrowQuery.addEventListener('change', changedNarrow);
    window.addEventListener('languagechange', changedLanguage);
    window.addEventListener('resize', changedWindow);
    const cleanup = () => {
      drops.stop();
      clearInterval(appearancePoll);
      clearTimeout(reanchorTimer);
      colorScheme.removeEventListener('change', changedTheme);
      narrowQuery.removeEventListener('change', changedNarrow);
      window.removeEventListener('languagechange', changedLanguage);
      window.removeEventListener('resize', changedWindow);
    };
    void (async () => {
      try {
        unlisteners.push(
          await listen<{ id: number }>('memo-lifecycle', async (event) => {
            if ($installingUpdate) {
              await native('finish_lifecycle', { id: event.payload.id, saved: false }).catch(
                () => {},
              );
              return;
            }
            if (lifecyclePending) return;
            sections.cancel();
            draftFocus.cancel();
            noteNavigation.cancel();
            lifecyclePending = true;
            try {
              await editor.finishLifecycle(() =>
                native('finish_lifecycle', { id: event.payload.id, saved: true }),
              );
            } catch (error) {
              failure = error;
              await native('finish_lifecycle', { id: event.payload.id, saved: false });
            } finally {
              lifecyclePending = false;
            }
          }),
        );
        unlisteners.push(
          await listen<number>('memo-new', ({ payload }) => {
            touchStartup();
            void newNote(payload);
          }),
        );
        unlisteners.push(
          await listen('memo-sync', () => {
            void run(synchronize);
          }),
        );
        await native('frontend_ready');
        void watchUpdates()
          .then((stop) => {
            if (editorDisposed) stop();
            else unlisteners.push(stop);
          })
          .catch(() => {
            void refreshUpdates();
          });
        runtime = await native<RuntimeInfo>('runtime_info');
        if (runtime.linux) {
          const stop = await listen<NativeImageDrop>('memo-image-drop', ({ payload }) => {
            if (!editorDisposed) drops.native(payload);
          });
          if (editorDisposed) stop();
          else unlisteners.push(stop);
        }
        await refreshState(true);
        await readNativePresentation();
        if (state) await restoreUpdatedNote();
        foreground();
        void checkScheduledBackup();
        scheduledBackupTimer = setInterval(() => void checkScheduledBackup(), 60_000);
        poll = setInterval(() => {
          if (polling || busy || lifecyclePending) return;
          polling = true;
          void refreshState().finally(() => {
            polling = false;
          });
        }, 1000);
      } catch (error) {
        failure = error;
      } finally {
        booting = false;
        if (editorPage === 'welcome') void tick().then(focusWelcome);
      }
    })();
    return cleanup;
  });
  onDestroy(() => {
    rendering.cancel();
    projection.destroy();
    frames.request(null);
    sections.cancel();
    draftFocus.cancel();
    editorDisposed = true;
    statusRefresh.invalidate();
    noteNavigation.cancel();
    ++highlightRequest;
    clearTimeout(highlightTimer);
    clearInterval(poll);
    clearInterval(scheduledBackupTimer);
    clearTimeout(searchTimer);
    unlisteners.forEach((stop) => stop());
    editor.dispose();
  });
</script>

<svelte:window
  on:pointerdown={(event) => {
    touchStartup();
    draftFocus.cancel();
    helpPointerOrigin = event.target instanceof Element && !!event.target.closest('[data-help]');
    closeMenus(event.target instanceof Node ? event.target : undefined);
  }}
  on:click={(event) => {
    // Help disclosures close only on the click phase and only when the pointer
    // both landed and went down outside every help. Closing on pointerdown would
    // shift the layout before a neighbouring disclosure's activation completed,
    // swallowing its click; helps never exclude each other. Tracking the
    // pointerdown origin keeps a drag-select that overshoots the description
    // from collapsing the text under the just-created selection.
    if (
      !helpPointerOrigin &&
      event.target instanceof Element &&
      !event.target.closest('[data-help]')
    ) {
      window.dispatchEvent(new Event('djhx-close-help'));
    }
  }}
  on:focusin={(event) => {
    // Clicking non-focusable prose may focus body. Do not collapse the text
    // beneath an active selection; the window click handler closes helps.
    if (
      event.target instanceof HTMLElement &&
      event.target !== document.body &&
      event.target !== document.documentElement
    ) {
      if (event.target !== draftFocusOrigin) draftFocus.cancel();
      closeMenus(event.target);
    }
  }}
  on:blur={() => {
    draftFocus.cancel();
    blur();
  }}
  on:focus={foreground}
  on:online={() => {
    void call({ action: 'sync' }).catch(() => {});
  }}
  on:keydown={(event) => {
    touchStartup();
    if (event.key === 'Tab' || event.key === 'Escape') draftFocus.cancel();
    // Guard 1: an inner handler (editor keymap, find panel, modal) already consumed the key.
    if (event.defaultPrevented) return;
    // Guard 2: never intercept during IME composition.
    if (event.isComposing || event.keyCode === 229) return;
    // Guard 3: modal context blocks navigation shortcuts, except saving.
    const modalOpen = modalDepth > 0;
    if (event.ctrlKey && !event.altKey) {
      const key = event.key.toLowerCase();
      if (key === 'n') {
        if (editor.composing || sourceView?.compositionStarted) return;
        event.preventDefault();
        if (!modalOpen && !event.repeat) void newNote();
        return;
      }
      if (key === 's') {
        event.preventDefault();
        void run(() => editor.flush());
        return;
      }
      if (key === 'w' && !event.shiftKey) {
        event.preventDefault();
        if (modalOpen || event.repeat || busy || lifecyclePending || transitioning) return;
        if (editorPage === 'welcome') closeWelcomeWindow();
        else void run(closeCurrentDocument);
        return;
      }
      if ((key === 'f' || key === 'h') && !event.shiftKey) {
        event.preventDefault();
        if (!modalOpen) void openInNoteFind(key === 'h');
        return;
      }
      if (key === 'f' && event.shiftKey) {
        event.preventDefault();
        if (!modalOpen) openGlobalSearch();
        return;
      }
    }
    if (event.key === 'Escape' && !modalOpen) {
      if (editorFocused) {
        event.preventDefault();
        focusNoteList();
      } else {
        closeMenus(undefined, true);
        if (selecting && !busy) clearListActions();
      }
    }
  }}
/>
<svelte:document
  on:visibilitychange={() => {
    if (document.visibilityState === 'hidden') {
      draftFocus.cancel();
      blur();
    } else foreground();
  }}
/>

<!-- The installing workspace and any open settings dialog are inert. -->
{#if $installingUpdate}<span class="handoff-status" role="status"
    >{zh ? '正在保存并准备更新…' : 'Saving and preparing the update…'}</span
  >{/if}
<main
  class="app-shell"
  class:list-collapsed={!listVisible}
  aria-busy={booting}
  inert={modalDepth > 0 || ($installingUpdate && !editor.composing)}
>
  <nav class="nav-rail" aria-label={t('navigation')}>
    <button
      class="rail-button primary-icon"
      aria-label={t('newNote')}
      title={t('newNote') + ' · Ctrl N'}
      disabled={busy || booting || !!state?.profile.read_only || activeMismatch || !!bootstrapInfo}
      on:click={() => newNote()}><Icon name="plus" size={24} /></button
    >
    <div class="rail-group">
      <button
        class="rail-button"
        class:active={!trash}
        aria-label={t('allNotes')}
        title={t('allNotes')}
        aria-pressed={!trash}
        on:click={() => changeSection(false)}><Icon name="file-text" /></button
      >
      <button
        class="rail-button"
        class:active={trash}
        aria-label={t('trash')}
        title={t('trash')}
        aria-pressed={trash}
        on:click={() => changeSection(true)}><Icon name="recycle" /></button
      >
    </div>
    <div class="rail-bottom">
      <button
        class="rail-button"
        bind:this={gear}
        class:update-badge={prompt === 'badge'}
        aria-label={gearLabel}
        title={gearLabel}
        on:click={() => run(() => openSettings(prompt === 'badge' ? 'updates' : 'appearance'))}
        ><Icon name="settings" /></button
      >
    </div>
  </nav>
  <section
    id="note-list"
    class="note-column"
    class:concealed={!listVisible}
    aria-label={t('noteList')}
  >
    <header class="list-header">
      <div class="list-heading">
        <div class="list-heading-main">
          <h1>{t(trash ? 'trash' : 'allNotes')}</h1>
          {#if sectionWaiting}<span role="status" aria-label={t('opening')}>…</span>{/if}
          {#if state}<span
              class="list-space-label"
              title={profileLabel(state.profile, t, language, preferences.timeZone)}
              >{state.profile.kind === 'account'
                ? state.profile.username || t('accountSpace')
                : t(state.profile.kind === 'recovery' ? 'recoveryShort' : 'localShort')}</span
            >{/if}
        </div>
        <div
          class="list-heading-actions"
          class:selecting
          role="toolbar"
          aria-label={t(selecting ? 'selectNotes' : 'noteList')}
        >
          {#if selecting}
            <button
              class="icon-button selection-exit"
              disabled={busy}
              aria-label={t('cancel')}
              title={t('cancel')}
              bind:this={selectionExitButton}
              on:click={async () => {
                clearListActions();
                await tick();
                selectNotesButton?.focus();
              }}><Icon name="x" size={18} /></button
            >
            <strong class="selection-count">{t('selectedCount', { count: selection.size })}</strong>
            <button
              class="selection-all"
              class:checked={selection.size === notes.length && notes.length > 0}
              disabled={busy || !notes.length}
              title={t('selectAll')}
              aria-label={t('selectAll')}
              aria-pressed={selection.size === notes.length && notes.length > 0}
              on:click={() => {
                selection =
                  selection.size === notes.length ? new Set() : new Set(notes.map((n) => n.id));
              }}
            >
              <span class="selection-check" aria-hidden="true"
                >{#if selection.size === notes.length && notes.length > 0}<Icon
                    name="check"
                    size={12}
                  />{/if}</span
              >{t('selectAllShort')}
            </button>
            {#if trash}
              <button
                class="icon-button selection-restore"
                disabled={busy || !selection.size}
                aria-label={t('restoreNote')}
                title={t('restoreNote')}
                on:click={() => run(() => batchRestore())}
                ><Icon name="rotate-ccw" size={18} /></button
              >
              <button
                class="icon-button selection-trash"
                disabled={busy || !selection.size}
                aria-label={t('purgeNote')}
                title={t('purgeNote')}
                on:click={openBatchPurgeConfirmation}><Icon name="trash-2" size={18} /></button
              >
            {:else}
              <button
                class="icon-button selection-trash"
                disabled={busy || !selection.size}
                aria-label={t('moveToTrash')}
                title={t('moveToTrash')}
                on:click={() => run(() => batchTrash())}><Icon name="trash-2" size={18} /></button
              >
            {/if}
          {:else}
            {#if !bootstrapInfo}<span class="list-record-count"
                >{t(query ? 'matches' : 'records', { count: notes.length })}</span
              >{/if}
            <button
              class="icon-button list-select-button"
              title={t('selectNotes')}
              disabled={busy || !state || state.profile.read_only || !!bootstrapInfo}
              aria-label={t('selectNotes')}
              bind:this={selectNotesButton}
              on:click={async () => {
                selecting = true;
                selection = new Set();
                await tick();
                selectionExitButton?.focus();
              }}
            >
              <Icon name="list-checks" size={18} />
            </button>
            <button
              class="icon-button"
              aria-label={t('refreshList')}
              title={t('refresh')}
              disabled={busy}
              on:click={() => run(() => refreshState(true))}
              ><Icon name="refresh-cw" size={16} /></button
            >
            <details class="action-menu" data-menu>
              <!-- svelte-ignore a11y_no_redundant_roles (WebKitGTK exposes an unknown AT-SPI role without this explicit role.) -->
              <summary
                role="button"
                class="icon-button"
                aria-label={t('moreActions')}
                title={t('moreActions')}><Icon name="ellipsis" /></summary
              >
              <div class="menu-panel">
                <button
                  disabled={!state || busy || state.profile.read_only || !!bootstrapInfo}
                  on:click={(event) => menuAction(event, importMarkdown)}
                  ><Icon name="file-input" />{t('importNote')}</button
                >
                {#if pendingMarkdown}<button
                    on:click={() => {
                      pendingMarkdown = null;
                    }}><Icon name="x" />{t('cancel')} · {t('importNote')}</button
                  >{/if}
                <button
                  disabled={!state || busy || !!bootstrapInfo}
                  on:click={(event) => menuAction(event, exportNotes)}
                  ><Icon name="file-output" />{t(
                    trash ? 'exportTrashZip' : 'exportNoteSetZip',
                  )}</button
                >
              </div>
            </details>
          {/if}
        </div>
      </div>
      <label class="search"
        ><Icon name="search" size={20} /><input
          aria-label={t('searchCurrent')}
          bind:value={query}
          disabled={busy}
          on:input={search}
          placeholder={t('searchNotes')}
        /></label
      >
    </header>
    <div class="notes-scroll" bind:this={notesList}>
      {#if bootstrapInfo}
        <div class="list-empty" role="status">{t('bootstrapTitle')}</div>
      {:else}
        {#each notes as note (note.id)}
          {@const excerpt = noteExcerpt(note.content)}
          <button
            class="note-card"
            data-note-id={note.id}
            class:selected={selecting ? selection.has(note.id) : currentNoteId === note.id}
            aria-pressed={selecting ? selection.has(note.id) : undefined}
            on:click={() => (selecting ? toggleSelection(note.id) : selectNote(note))}
            disabled={busy}
          >
            {#if selecting}<span
                class="selection-check note-check"
                class:checked={selection.has(note.id)}
                aria-hidden="true"
                >{#if selection.has(note.id)}<Icon name="check" size={13} />{/if}</span
              >{/if}
            <div class="note-card-body">
              <div class="note-card-title">{note.content.trim() ? note.title : t('untitled')}</div>
              {#if note.purge_state === 'pending'}<p>
                  {t('purgePending')}
                </p>{:else if note.purge_state === 'rejected'}<p>{t('purgeRejected')}</p>{/if}
              {#if excerpt}<p>{excerpt}</p>{/if}
              <div class="note-meta">
                <time>{time(note.updated_at, language, preferences.timeZone)}</time>
                {#if note.conflict}<span class="conflict-chip">{t('conflictCopy')}</span
                  >{:else if note.sync_state === 'pending'}<span
                    class="pending-dot"
                    title={t('pendingShort')}
                  ></span>{/if}
              </div>
            </div>
          </button>
        {:else}
          <div class="list-empty">
            <Icon name={query ? 'search' : trash ? 'trash-2' : 'file-text'} size={24} /><strong
              >{t(query ? 'noSearchResults' : trash ? 'emptyTrash' : 'noNotesYet')}</strong
            >
          </div>
        {/each}
      {/if}
    </div>
  </section>
  <section class="workspace" aria-label={t('noteEditor')}>
    <header class="workspace-header">
      <button
        class="icon-button"
        aria-label={t(listVisible ? 'hideNoteList' : 'showNoteList')}
        title={t(listVisible ? 'hideNoteList' : 'showNoteList')}
        aria-expanded={listVisible}
        aria-controls="note-list"
        on:click={() => setListVisible(!listVisible)}><Icon name="panel-left" /></button
      >
      {#if !listVisible && state}<button
          class="space-chip"
          title={profileLabel(state.profile, t, language, preferences.timeZone)}
          on:click={() => run(() => openSettings('accounts', 'profiles'))}
          >{profileLabel(state.profile, t, language, preferences.timeZone)}</button
        >{/if}
      {#if editorPage !== 'welcome'}<strong class="document-title"
          >{editor.note ? title : t('newDraft')}</strong
        >{/if}
      {#if editorPage !== 'welcome'}<div class="editor-actions">
          {#if editor.note?.deleted}
            <button
              class="icon-button"
              aria-label={t('searchCurrent')}
              title={t('searchCurrent')}
              on:click={() => openInNoteFind()}><Icon name="search" /></button
            >
          {:else}
            <div class="view-switch" aria-label={t('editorMode')}>
              <button
                class:chosen={mode === 'source'}
                aria-label={t('source')}
                title={t('source')}
                aria-pressed={effectiveMode === 'source'}
                on:click={() => setEditorMode('source', true)}><Icon name="pencil" /></button
              >
              <button
                class:chosen={mode === 'preview'}
                aria-label={t('preview')}
                title={t('preview')}
                aria-pressed={effectiveMode === 'preview'}
                on:click={async () => {
                  setEditorMode('preview', true);
                  await tick();
                  previewPane?.focus({ preventScroll: true });
                }}><Icon name="eye" /></button
              >
              <button
                class:chosen={mode === 'split'}
                aria-label={t('split')}
                title={t('split')}
                aria-pressed={effectiveMode === 'split'}
                on:click={() => setEditorMode('split', true)}><Icon name="columns-2" /></button
              >
            </div>
          {/if}
          <button
            class="icon-button"
            class:chosen={preferences.outlineVisible}
            aria-pressed={preferences.outlineVisible}
            aria-label={t('outlineTitle')}
            title={t('outlineTitle')}
            on:click={() => {
              preferences.outlineVisible = !preferences.outlineVisible;
              updatePreferences();
            }}><Icon name="table-of-contents" size={18} /></button
          >
          {#if effectiveMode === 'split'}<button
              class="icon-button"
              class:chosen={preferences.splitScrollSync}
              aria-pressed={preferences.splitScrollSync}
              aria-label={t('splitScrollSync')}
              title={t('splitScrollSync')}
              on:click={() => {
                void commitPreference({ splitScrollSync: !preferences.splitScrollSync });
              }}><Icon name="arrow-down-up" size={18} /></button
            >{/if}
          {#if preferences.markdownLintEnabled && !editor.note?.deleted}<button
              class="icon-button"
              aria-label={t('lintProblems')}
              title={t('lintProblems')}
              on:click={() => {
                setEditorMode('source', false);
                openLint?.();
              }}><Icon name="spell-check" size={18} /></button
            >{/if}
          <details class="action-menu" data-menu>
            <!-- svelte-ignore a11y_no_redundant_roles (WebKitGTK exposes an unknown AT-SPI role without this explicit role.) -->
            <summary
              role="button"
              class="icon-button"
              aria-label={t('noteActions')}
              title={t('noteActions')}><Icon name="ellipsis" /></summary
            >
            <div class="menu-panel">
              {#if state?.attachments?.insert && !editor.note?.deleted}
                <button
                  disabled={busy || lifecyclePending || activeMismatch}
                  on:click={(event) => menuAction(event, insertImage)}
                  ><Icon name="file-input" />{t('attachmentInsert')}</button
                >
              {/if}
              <button
                disabled={busy || !editor.content}
                on:click={(event) => menuAction(event, copyBuffer)}
                ><Icon name="copy" />{t('copyMarkdownSource')}</button
              >
              <button
                disabled={busy ||
                  !editor.content.trim() ||
                  ['pending', 'purged'].includes(editor.note?.purge_state ?? '')}
                on:click={(event) => menuAction(event, exportCurrentNote)}
                ><Icon name="file-output" />{t('exportCurrentNote')}</button
              >
              {#if !editor.note?.deleted && !state?.profile.read_only && !['pending', 'purged'].includes(editor.note?.purge_state ?? '')}
                <button
                  disabled={busy || editor.composing || !editor.content.trim() || activeMismatch}
                  on:click={(event) => menuAction(event, () => openShare(true))}
                  ><Icon name="globe" />{t('shareNote')}</button
                >
              {/if}
              <hr />
              {#if editor.note?.deleted && editor.note.purge_state !== 'purged'}<button
                  class="danger"
                  disabled={busy ||
                    state?.profile.read_only ||
                    editor.note.purge_state === 'pending'}
                  on:click={(event) =>
                    menuAction(event, () => {
                      purgeConfirmation = {
                        id: editor.note!.id,
                        profile: state!.profile.id,
                        generation: editor.note!.generation,
                      };
                    })}><Icon name="trash-2" />{t('purgeNote')}</button
                >
              {:else if !editor.note?.deleted}<button
                  class="danger"
                  disabled={busy || !editor.note || state?.profile.read_only}
                  on:click={(event) => menuAction(event, () => setDeleted(true))}
                  ><Icon name="trash-2" />{t('moveToTrash')}</button
                >{/if}
            </div>
          </details>
        </div>{/if}
    </header>
    {#if runtime && !runtime.tray_available}<div
        class="info-strip compact-notice"
        title={t('trayUnavailable')}
      >
        <Icon name="info" size={16} /><span>{t('closeToQuitHelp')}</span>
      </div>{/if}
    {#if state && !state.credential_persistent && state.profile.kind === 'account' && state.sync.state !== 'auth_required'}<div
        class="info-strip warning-strip"
      >
        {t('keyringUnavailable')}
      </div>{/if}
    {#if state?.sync.state === 'auth_required'}<div class="info-strip warning-strip">
        {t('signInAgainHelp')}<button
          on:click={() =>
            run(async () => {
              openAuthForm(true);
              await openSettings('accounts', 'auth-form');
            })}>{t('signInAgain')}</button
        >
      </div>{/if}
    {#if state?.sync.state === 'recovery_required'}<div class="info-strip warning-strip">
        {t('recoveryHelp')}<button on:click={() => run(() => openSettings('backup', 'copy'))}
          >{t('view')}</button
        >
      </div>{/if}
    {#if state?.profile.read_only}<div class="info-strip">
        {t('readOnlyHelp')}
      </div>{/if}
    {#if refreshIssue?.warn}
      <div class="info-strip warning-strip" role="status">
        {t('refreshRetrying')}
        {#if refreshIssue.message}{errorMessageText(refreshIssue.message, language)}{/if}
      </div>
    {/if}
    {#if failure}<div class="message error-message" role="alert">
        <span>{errorText(failure, language)}</span>
        {#if retrySection && retrySection.error === failure}
          <button on:click={() => retrySection && changeSection(retrySection.target)}
            >{t('retry')}</button
          >
        {/if}
        <button
          aria-label={t('dismiss')}
          title={t('dismiss')}
          on:click={() => {
            failure = null;
          }}><Icon name="x" size={20} /></button
        >
      </div>{:else if notice}<div class="message success-message" role="status">
        <span>{notice ? t(notice.key, notice.args) : ''}</span><button
          aria-label={t('dismiss')}
          title={t('dismiss')}
          on:click={() => {
            notice = null;
          }}><Icon name="x" size={20} /></button
        >
      </div>{/if}
    {#if editor.error || activeMismatch}<div class="save-rescue">
        <strong>{t('inputPreserved')}</strong><span
          >{editor.generationConflict ? t('generationHelp') : t('saveHelp')}</span
        >
        <div>
          {#if !activeMismatch}<button
              on:click={() =>
                run(() => (editor.generationConflict ? editor.saveAsCopy() : editor.flush()))}
              >{editor.generationConflict ? t('saveAsCopy') : t('retrySave')}</button
            >{/if}<button on:click={() => run(copyBuffer)}>{t('copyText')}</button><button
            on:click={() => run(() => rescue(activeMismatch))}
            >{activeMismatch ? t('rescueSwitch') : t('exportCurrent')}</button
          >
        </div>
      </div>{/if}
    {#if editor.note?.conflict}<div class="conflict-banner">
        <strong>{t('conflictCopy')}</strong><span
          >{editor.note.conflict.reason === 'stale_delete' ? t('staleDelete') : t('conflictHelp')}
          {t('conflictSource', {
            name: editor.note.conflict.source_device_name,
            time: time(editor.note.conflict.detected_at, language, preferences.timeZone),
          })}</span
        ><small>{t('originalNote', { id: editor.note.conflict.source_note_id })}</small>
      </div>{/if}
    {#if editor.note?.purge_state === 'purged'}<div class="info-strip warning-strip">
        {t('notePurged')}
      </div>
    {:else if editor.note?.purge_state === 'pending'}<div class="info-strip warning-strip">
        {t('purgePending')}
      </div>
    {:else if editor.note?.purge_state === 'rejected'}<div class="info-strip warning-strip">
        {t('purgeRejected')}
      </div>
    {/if}
    {#if editor.note?.deleted && !['pending', 'purged'].includes(editor.note.purge_state ?? '')}<div
        class="info-strip warning-strip"
      >
        {t('deletedHelp')}<button
          class="primary-button"
          disabled={busy || state?.profile.read_only}
          on:click={() => run(() => setDeleted(false))}>{t('restoreNote')}</button
        >
      </div>{/if}
    {#if booting}<div class="boot-state">{t('openingLocal')}</div>{:else if !state}<div
        class="boot-state"
      >
        {t('openFailed')}<button on:click={() => run(() => refreshState(true))}>{t('retry')}</button
        >
      </div>{:else if bootstrapInfo}<div class="welcome">
        <div class="welcome-panel">
          <h2>{t('bootstrapTitle')}</h2>
          <p role="status">{bootstrapLabel}</p>
          {#if state.sync.error}<p>{coreErrorText(state.sync.error, language)}</p>{/if}
          <div class="welcome-actions">
            {#if ['paused', 'failed', 'retry_wait'].includes(bootstrapInfo.phase)}
              <button
                class="welcome-action"
                disabled={busy}
                on:click={() => run(() => bootstrapControl(false))}>{t('retry')}</button
              >
            {/if}
            <button
              class="welcome-action"
              disabled={busy}
              on:click={() => run(() => bootstrapControl(true))}>{t('bootstrapCancel')}</button
            >
            <button class="welcome-action" on:click={openGlobalSearch}>{t('searchNotes')}</button>
          </div>
        </div>
      </div>{:else if editorPage === 'welcome'}<div
        class="welcome"
        role="region"
        aria-label={t('noteEditor')}
      >
        <div class="welcome-panel">
          <div class="welcome-actions">
            <button
              class="welcome-action"
              disabled={busy ||
                booting ||
                !!state?.profile.read_only ||
                activeMismatch ||
                lifecyclePending}
              title={state?.profile.read_only
                ? t('recoveryReadOnlyError')
                : busy || lifecyclePending
                  ? t('processing')
                  : t('newNote')}
              on:click={() => newNote()}
            >
              <Icon name="plus" size={20} /><span class="welcome-action-label">{t('newNote')}</span
              ><kbd>Ctrl+N</kbd>
            </button>
            <button class="welcome-action" on:click={openGlobalSearch}>
              <Icon name="search" size={20} /><span class="welcome-action-label"
                >{t('searchNotes')}</span
              ><kbd>Ctrl+Shift+F</kbd>
            </button>
            <button
              class="welcome-action"
              disabled={busy || booting || lifecyclePending || transitioning}
              on:click={closeWelcomeWindow}
            >
              <Icon name="log-out" size={20} /><span class="welcome-action-label"
                >{t('closeWindow')}</span
              ><kbd>Ctrl+W</kbd>
            </button>
          </div>
        </div>
      </div>{:else}
      {#if editor.note?.deleted}
        {#key documentKey}
          <PreviewFind
            bind:this={previewFind}
            pane={previewPane}
            source={editor.content}
            {language}
            copySource={() => run(copyBuffer)}
          />
        {/key}
      {/if}
      <div class="editor-region">
        {#if preferences.outlineVisible}<aside
            class="outline-panel"
            aria-busy={!freshPreview}
            class:overlay={narrow}
            aria-label={t('outlineTitle')}
          >
            <div class="outline-heading">
              <strong>{t('outlineTitle')}</strong>
              <button
                class="icon-button"
                aria-label={t('close')}
                title={t('close')}
                on:click={() => {
                  preferences.outlineVisible = false;
                  updatePreferences();
                }}><Icon name="x" size={16} /></button
              >
            </div>
            {#if outline.length}<div class="outline-list">
                <OutlineList
                  headings={outline}
                  {language}
                  disabled={!freshPreview}
                  jump={jumpToHeading}
                  view={effectiveMode === 'preview' ? undefined : sourceView}
                  preview={effectiveMode === 'preview' ? previewPane : undefined}
                />
              </div>{:else}<div class="outline-empty">
                {freshPreview ? t('outlineEmpty') : t('bootstrapPreparing')}
              </div>{/if}
          </aside>{/if}
        <div
          class="editor-body"
          class:split={effectiveMode === 'split'}
          use:splitScroll={{
            enabled:
              effectiveMode === 'split' &&
              preferences.splitScrollSync &&
              freshPreview &&
              !editor.composing,
            view: sourceView,
            documentKey,
            version: scrollVersion,
          }}
        >
          <div
            class="source-pane"
            class:concealed={effectiveMode === 'preview'}
            aria-hidden={effectiveMode === 'preview'}
          >
            {#key state?.profile.id}<Editor
                documentId={editor.documentId}
                createdFromDraft={editor.note ? editor.draftDocumentId : undefined}
                documentGeneration={editor.note?.generation ?? 'draft'}
                drawEditorSelection={!!runtime?.linux}
                taskBefore={activeTaskLayout?.before}
                cacheable={!!editor.note &&
                  !editor.note.deleted &&
                  editor.note.purge_state !== 'purged'}
                value={editor.content}
                highlights={codeHighlights}
                composing={editor.composing}
                {language}
                lintEnabled={preferences.markdownLintEnabled && !editor.note?.deleted}
                onView={(view) => {
                  sourceView = view;
                }}
                onLintApi={(open) => {
                  openLint = open;
                }}
                onOutlineApi={(api) => (outlineApi = api)}
                readonly={readOnly}
                onPasteImage={(file) =>
                  run(async () => {
                    if (!file) throw new LocalizedError('pasteSingleImage');
                    if (!imageInFlight && !activeMismatch) await insertImage(file);
                  })}
                onEdit={(text) => editor.edit(text)}
                onComposition={(active) => {
                  editor.setComposing(active);
                  if (!active && pendingReanchor) {
                    pendingReanchor = false;
                    reanchorEditor();
                  }
                }}
                onFocus={handleEditorFocus}
                onBlur={handleEditorBlur}
                onFindApi={receiveFindApi}
              />{/key}
          </div>
          <div
            class="preview-pane"
            bind:this={previewPane}
            role="region"
            aria-label={t('safePreview')}
            use:previewSelection={{
              mode: effectiveMode,
              empty: !editor.content.trim(),
              imageLabel: t('imageLabel'),
            }}
            class:concealed={effectiveMode === 'source'}
            aria-hidden={effectiveMode === 'source'}
          >
            {#if editor.content}
              <article
                class="markdown"
                use:previewEvents
                use:imageActions={{
                  provider: nativePictures,
                  language,
                  snapshot: imageKey,
                  markup: preview,
                  enabled:
                    freshPreview &&
                    !!imageKey &&
                    imageFrame?.key === imageKey &&
                    imageFrame.status === 'ready',
                  onViewerChange: (key) => (openedImageKey = key),
                }}
                use:previewContent={{
                  markup: preview,
                  blocks: displayed?.blocks,
                  withdraw: withdrawImages(
                    displayed?.grants,
                    matchingImages ? (imageLayout ?? null) : null,
                  ),
                  documentKey,
                  grants:
                    freshPreview && displayed?.grants === imageLayout?.nodes
                      ? imageLayout?.grants
                      : undefined,
                }}
                role="document"
                aria-label={t('safePreview')}
              ></article>
            {:else}
              <div class="markdown preview-empty" role="document" aria-label={t('safePreview')}>
                <Icon name="file-text" size={24} />
                <h2>{t('emptyNoteTitle')}</h2>
              </div>
            {/if}
          </div>
        </div>
      </div>{/if}
    {#if prompt === 'restart' || prompt === 'view' || $installingUpdate || (failedRestart && $updateFeedback)}
      <div class="restart-bar" use:updateFocus>
        {#if $installingUpdate}
          <span role="status"
            >{zh ? '正在保存并准备更新…' : 'Saving and preparing the update…'}</span
          >
        {:else}
          {#if failedRestart && $updateFeedback}
            <span role="alert"
              >{updateErrors[$updateFeedback]?.[zh ? 0 : 1] ??
                (zh ? '更新未完成。' : 'Update incomplete.')}</span
            >
            {#if prompt !== 'view'}
              <button
                on:click={() => {
                  failedRestart = false;
                  void openSettings('updates');
                }}>{t('updatesTab')}</button
              >
            {/if}
          {/if}
          {#if prompt === 'restart'}
            {#if $updateStatus?.target === 'linux-x86_64-deb'}
              <span
                >{zh
                  ? '系统将请求授权安装此软件和必要依赖。'
                  : 'The system will ask to install this app and required dependencies.'}</span
              >
            {/if}
            <button
              class="primary-button"
              data-action="restart-update"
              use:updateFocus
              disabled={busy ||
                booting ||
                $updateCommandPending ||
                lifecyclePending ||
                imageInFlight ||
                activeMismatch ||
                transitioning ||
                preferenceTransfer}
              on:click={installUpdate}
            >
              <Icon name="rotate-ccw" size={16} />{updateTitle} · v{$updateStatus?.candidate
                ?.version}
            </button>
          {:else if prompt === 'view'}
            {#if !failedRestart || !$updateFeedback}
              <span
                >{zh
                  ? '更新已下载并核验，需手动安装。'
                  : 'Update verified. Manual installation required.'}</span
              >
            {/if}
            <button
              class="primary-button"
              use:updateFocus
              data-action="view-update"
              on:click={() => {
                failedRestart = false;
                void openSettings('updates');
              }}
            >
              {zh ? '查看更新' : 'View update'} · v{$updateStatus?.candidate?.version}
            </button>
          {/if}
        {/if}
      </div>
    {/if}
    <footer class="editor-footer">
      <details class="status-popover" data-menu>
        <!-- svelte-ignore a11y_no_redundant_roles (WebKitGTK exposes an unknown AT-SPI role without this explicit role.) -->
        <summary
          role="button"
          class="status-button"
          class:error={!!editor.error ||
            state?.sync.state === 'error' ||
            state?.sync.state === 'auth_required' ||
            state?.sync.state === 'recovery_required'}
          aria-label={t('statusDetails')}
          title={t('statusDetails')}
        >
          <Icon name={editor.error ? 'circle-alert' : 'file-text'} size={16} />
          <span>{saveShortLabel}</span><span class="status-divider"></span>
          <Icon
            name={state?.profile.kind !== 'account'
              ? 'file-text'
              : state.sync.state === 'offline'
                ? 'cloud-off'
                : ['error', 'auth_required', 'recovery_required'].includes(state.sync.state)
                  ? 'circle-alert'
                  : 'cloud'}
            size={16}
          />
          <span
            class:cloud-warning={state?.sync.state === 'error' ||
              state?.sync.state === 'auth_required' ||
              state?.sync.state === 'recovery_required'}>{syncSummaryLabel}</span
          ><Icon name="chevron-down" size={14} />
        </summary>
        <div class="status-panel">
          <div class="status-panel-heading">
            <h3>{t('statusDetails')}</h3>
            <button
              class="icon-button"
              aria-label={t('close')}
              title={t('close')}
              on:click={(event) => {
                const menu = event.currentTarget.closest('details');
                if (menu) {
                  menu.open = false;
                  menu.querySelector('summary')?.focus();
                }
              }}><Icon name="x" size={18} /></button
            >
          </div>
          <dl class="status-details">
            {#if state}
              <dt>{t('currentSpace')}</dt>
              <dd>{profileLabel(state.profile, t, language, preferences.timeZone)}</dd>
            {/if}
            <dt>{t('localStatus')}</dt>
            <dd>{saveLabel}</dd>
            <dt>{t('cloudStatus')}</dt>
            <dd>{syncLabel}</dd>
            <dt>{t('lastSync')}</dt>
            <dd>{time(state?.sync.last_success ?? null, language, preferences.timeZone)}</dd>
            {#if lastRefreshError?.message}
              <dt>{t('lastRefreshError')}</dt>
              <dd>{t(lastRefreshError.operation)} · {t(lastRefreshError.message.key)}</dd>
            {/if}
          </dl>
          {#if runtime && !runtime.tray_available}<p class="help-text">
              {t('trayUnavailable')}
            </p>{/if}
          {#if state?.sync.error}<p class="inline-error">
              {coreErrorText(state.sync.error, language)}
            </p>{/if}
          <div class="status-panel-actions">
            <button
              class="secondary-button"
              disabled={busy}
              on:click={(event) => menuAction(event, () => openSettings('accounts', 'profiles'))}
            >
              <Icon name="settings" size={16} />{t('spaceSettings')}
            </button>
            {#if state?.profile.kind === 'account'}<button
                class="primary-button"
                disabled={busy}
                on:click={(event) => menuAction(event, synchronize)}
              >
                <Icon name="refresh-cw" size={16} />{t('syncNow')}
              </button>{/if}
          </div>
        </div>
      </details>
      <span class="character-count"
        >{t('characters', { count: characters.toLocaleString(language) })}</span
      >
    </footer>
  </section>
</main>

{#if globalSearchOpen}
  <div class="modal-backdrop" role="presentation">
    <div
      class="global-search-dialog"
      use:modal={() => {
        globalSearchOpen = false;
      }}
      role="dialog"
      aria-modal="true"
      aria-label={t('globalSearch')}
      tabindex="-1"
    >
      <GlobalSearch
        {language}
        timeZone={preferences.timeZone}
        profileId={state?.profile.id ?? 'local'}
        profiles={state?.profiles ?? []}
        onClose={() => {
          globalSearchOpen = false;
        }}
        onOpenNote={openGlobalSearchHit}
      />
    </div>
  </div>
{/if}

{#if settings}
  <div class="modal-backdrop" role="presentation">
    <div
      class="settings-dialog"
      inert={modalDepth > 1 || $installingUpdate}
      use:modal={closeSettings}
      role="dialog"
      aria-modal="true"
      aria-labelledby="settings-heading"
      tabindex="-1"
    >
      <SettingsNav
        bind:this={settingsNav}
        {language}
        selected={settingsTab}
        version={runtime?.version}
        sectionsLabel={t('settingsSections')}
        navigate={openSettings}
      />
      <div class="settings-main">
        <header class="dialog-header">
          <h2 id="settings-category">{categories[settingsTab][language]}</h2>
          <button
            class="icon-button settings-close"
            aria-label={t('closeSettings')}
            title={t('closeSettings')}
            disabled={busy}
            on:click={closeSettings}><Icon name="x" size={20} /></button
          >
        </header>
        <div
          class="dialog-content"
          bind:this={settingsBody}
          data-page={settingsTab}
          aria-labelledby="settings-category"
          tabindex="-1"
        >
          {#if failure}<div class="inline-error" role="alert">
              {errorText(failure, language)}
            </div>{/if}
          {#if notice}<div class="inline-notice" role="status">
              {notice ? t(notice.key, notice.args) : ''}
            </div>{/if}

          {#if settingsTab === 'appearance'}
            <div class="preference-rows" aria-busy={committingPreference}>
              <fieldset class="themes" data-option="theme">
                <legend>{t('appearance')}</legend>
                <div>
                  {#each themes as theme (theme)}
                    <label class:chosen={preferences.theme === theme}>
                      <input
                        type="radio"
                        name="theme"
                        value={theme}
                        checked={preferences.theme === theme}
                        on:click|preventDefault={() => commitPreference({ theme })}
                      />
                      <span class="theme-preview" data-preview={theme} aria-hidden="true">
                        <i></i><i></i><i></i>
                      </span>
                      <span
                        >{t(theme === 'system' ? 'followSystem' : theme)}
                        {#if preferences.theme === theme}<Icon name="check" size={16} />{/if}
                      </span>
                    </label>
                  {/each}
                </div>
              </fieldset>
              <label class="field"
                >{t('language')}<select
                  disabled={preferenceTransfer}
                  data-option="language"
                  value={preferences.language}
                  on:change={(e) => choosePreference('language', e.currentTarget)}
                >
                  <option value="system">{t('followSystem')}</option><option value="zh-CN"
                    >简体中文</option
                  ><option value="en">English</option>
                </select></label
              >
              <label class="field"
                >{t('timeZone')}<select
                  disabled={preferenceTransfer}
                  data-option="timezone"
                  value={preferences.timeZone}
                  on:change={(e) => choosePreference('timeZone', e.currentTarget)}
                >
                  <option value="Asia/Shanghai">{t('shanghai')}</option><option value="UTC"
                    >{t('utc')}</option
                  ><option value="system">{t('followSystem')}</option>
                </select></label
              >

              <h3>{zh ? '编辑器' : 'Editor'}</h3>
              <div class="field help-field">
                <Help id="lint-help" heading={t('markdownLint')} label={t('helpTitle')}
                  >{t('lintHelp')}</Help
                >
                <input
                  aria-labelledby="lint-help-label"
                  aria-describedby="lint-help-text"
                  type="checkbox"
                  role="switch"
                  data-option="lint"
                  checked={preferences.markdownLintEnabled}
                  on:change={(e) => togglePreference('markdownLintEnabled', e.currentTarget)}
                />
              </div>
              <label class="field"
                >{t('splitScrollSync')}<input
                  type="checkbox"
                  role="switch"
                  data-option="split"
                  checked={preferences.splitScrollSync}
                  on:change={(e) => togglePreference('splitScrollSync', e.currentTarget)}
                /></label
              >

              {#if preferenceRetry}
                <p class="inline-error" role="alert">
                  {t('preferencesFailed')}
                  <button on:click={() => preferenceRetry && commitPreference(preferenceRetry)}
                    >{t('retry')}</button
                  >
                </p>
              {/if}
            </div>
          {:else if settingsTab === 'preferences'}
            <h3>{zh ? '可移植偏好' : 'Portable preferences'}</h3>
            <div class="settings-row">
              <div>
                {zh ? '保存为 JSON 文件' : 'Save as a JSON file'}
                <small
                  >{zh
                    ? '包含显示、编辑和软件更新偏好。'
                    : 'Includes display, editor and update preferences.'}</small
                >
              </div>
              <button
                class="secondary-button"
                disabled={busy || preferenceTransfer}
                data-option="export"
                on:click={() => run(() => transferPreferences(false))}
              >
                <Icon name="file-output" size={16} />{t('exportPreferences')}
              </button>
            </div>
            <div class="settings-row">
              <div>
                {zh ? '从 JSON 文件导入' : 'Load from a JSON file'}
                <small
                  >{zh
                    ? '确认前可查看差异、计费网络授权和镜像变化。'
                    : 'Review changes to preferences, metered network access and mirrors before confirming.'}</small
                >
              </div>
              <button
                class="secondary-button"
                disabled={busy || preferenceTransfer}
                data-option="import"
                on:click={() => run(() => transferPreferences(true))}
              >
                <Icon name="file-input" size={16} />{t('importPreferences')}
              </button>
            </div>
            {#if transferCanceled}<p role="status">{zh ? '已取消。' : 'Canceled.'}</p>{/if}
            <div class="settings-separator"></div>
            <h3>{zh ? '数据范围' : 'Included data'}</h3>
            <div class="settings-row">
              <div>
                {zh ? '笔记和附件' : 'Notes and attachments'}
                <small
                  >{zh
                    ? '请单独使用完整备份或开放格式导出。'
                    : 'Use a full backup or an open-format export.'}</small
                >
              </div>
              <button class="secondary-button" on:click={() => openSettings('backup', 'archive')}
                >{categories.backup[language]}</button
              >
            </div>
          {:else if settingsTab === 'accounts'}
            <div class="account-section-heading">
              <h3>{t('currentSpace')}</h3>
              {#if hasSavedAccounts}<button
                  class="secondary-button"
                  disabled={busy}
                  data-option="auth"
                  on:click={() => openAuthForm()}
                  ><Icon name="plus" size={16} />{t('addAccount')}</button
                >{/if}
            </div>
            <div class="profiles" data-option="profiles" data-fallback>
              {#each state?.profiles ?? [] as profile (profile.id)}<button
                  class:profile-selected={state?.profile.id === profile.id}
                  aria-pressed={state?.profile.id === profile.id}
                  disabled={busy}
                  on:click={() =>
                    run(async () => {
                      await switchProfile(profile.id);
                    })}
                  ><Icon
                    name={profile.kind === 'local'
                      ? 'file-text'
                      : profile.kind === 'recovery'
                        ? 'rotate-ccw'
                        : 'cloud'}
                    size={20}
                  />
                  <div>
                    <strong>{profileLabel(profile, t, language, preferences.timeZone)}</strong
                    ><small
                      >{profile.kind === 'local'
                        ? t('localOnly')
                        : profile.kind === 'recovery'
                          ? t('readOnly')
                          : profile.server_url}</small
                    >
                  </div>
                  <Icon
                    name={state?.profile.id === profile.id ? 'check' : 'chevron-down'}
                    size={16}
                  /></button
                >{/each}
            </div>
            {#if state?.profile.kind === 'account'}
              <p>
                {syncLabel} · {t('lastSync')}: {state.sync.last_success
                  ? time(state.sync.last_success, language, preferences.timeZone)
                  : t('neverSynced')}
              </p>
            {/if}
            {#if state && (state.profile.kind === 'local' || (state.profile.kind === 'account' && state.attachments?.insert && state.sync.state !== 'auth_required'))}
              <div data-option="usage">
                {#if fromSettingsSearch}
                  <button
                    class="secondary-button"
                    on:click={() => {
                      fromSettingsSearch = false;
                    }}>{t('imageCapacity')} · {t('refresh')}</button
                  >
                {:else}
                  {#key state.profile.id}<ImageStorage
                      profile={state.profile.id}
                      local={state.profile.kind === 'local'}
                      {t}
                    />{/key}{/if}
              </div>
            {/if}
            <div class="account-entry-actions">
              {#if state?.profile.kind === 'account'}<span class="help-text"
                  >{profileLabel(state.profile, t, language, preferences.timeZone)}</span
                >
                <button
                  class="text-button danger"
                  disabled={busy}
                  data-option="logout"
                  on:click={() => run(logout)}>{t('logout')}</button
                >{/if}
              {#if state?.profile.kind === 'account' && state.sync.state === 'auth_required'}
                <button class="primary-button" disabled={busy} on:click={() => openAuthForm(true)}
                  >{t('signInAgain')}</button
                >
              {/if}
            </div>
            {#if showAuthForm}<div class="auth-form-panel" data-option="auth-form">
                <div class="auth-heading">
                  <Help
                    id="account-help"
                    label={t('helpTitle')}
                    heading={reauthProfile
                      ? t('signInAgain')
                      : authMode === 'login'
                        ? t(hasSavedAccounts ? 'loginOther' : 'signInTitle')
                        : t('registerInvite')}>{t('accountHelp')}</Help
                  >
                  {#if !reauthProfile}<button
                      class="text-button"
                      disabled={busy}
                      on:click={() => {
                        authMode = authMode === 'login' ? 'register' : 'login';
                      }}
                    >
                      {authMode === 'login' ? t('registerLink') : t('loginLink')}
                    </button>{/if}
                  {#if hasSavedAccounts}<button
                      class="icon-button"
                      disabled={busy}
                      aria-label={t('close')}
                      on:click={closeAuthForm}><Icon name="x" size={18} /></button
                    >{/if}
                </div>
                <form
                  aria-describedby="account-help-text"
                  novalidate
                  on:submit|preventDefault={() => run(authenticate)}
                >
                  <fieldset disabled={busy}>
                    <label class="field"
                      >{t('serverAddress')}<input
                        type="url"
                        required
                        bind:value={serverUrl}
                        on:input={(event) => {
                          if (!reauthProfile) addServerDraft = event.currentTarget.value;
                        }}
                        readonly={!!reauthProfile}
                        placeholder={DEFAULT_SERVER_URL}
                        autocomplete="url"
                      />{#if runtime?.debug_http}<small>{t('debugServerHelp')}</small>{/if}</label
                    >
                    <div class="field-row">
                      <label class="field"
                        >{t('username')}<input
                          required
                          bind:value={username}
                          readonly={!!reauthProfile}
                          minlength="3"
                          maxlength="32"
                          pattern={'[a-z0-9][a-z0-9_-]{2,31}'}
                          autocomplete="username"
                          placeholder="your-name"
                        /></label
                      ><label class="field"
                        >{t('deviceName')}<input
                          required
                          bind:value={deviceName}
                          maxlength="128"
                          placeholder={t('devicePlaceholder')}
                        /></label
                      >
                    </div>
                    <label class="field"
                      >{t('password')}<input
                        type="password"
                        required
                        bind:value={password}
                        minlength="12"
                        maxlength="256"
                        autocomplete={authMode === 'register' ? 'new-password' : 'current-password'}
                        placeholder={t('passwordPlaceholder')}
                      /></label
                    >
                    {#if authMode === 'register'}<label class="field"
                        >{t('invite')}<input
                          required
                          bind:value={invite}
                          autocomplete="off"
                          placeholder={t('invitePlaceholder')}
                        /></label
                      >{/if}
                    <button class="primary-button auth-submit" disabled={busy}
                      >{busy
                        ? t('processing')
                        : authMode === 'login'
                          ? t('loginSubmit')
                          : t('registerSubmit')}</button
                    >
                  </fieldset>
                </form>
              </div>{/if}

            <section data-option="devices" tabindex="-1">
              <Help id="devices-help" heading={t('devicesTab')} label={t('helpTitle')}
                >{t('devicesHelp')}</Help
              >
              {#if state?.profile.kind !== 'account' || state.sync.state === 'auth_required'}<div
                  class="settings-empty"
                >
                  {t('devicesNeedAccount')}
                </div>{:else if !devicesRequested}
                <p>{zh ? '尚未加载设备列表。' : 'Device list not loaded.'}</p>
                <button class="secondary-button" on:click={() => void loadDevices()}
                  >{t('refresh')}</button
                >
              {:else if devicesLoading}<div class="settings-empty">
                  {t('devicesLoading')}
                </div>{:else}<div class="device-list" aria-describedby="devices-help-text">
                  {#if revokeError}<div class="inline-error">{t('revokeFailed')}</div>{/if}
                  {#if forgetError}<div class="inline-error">
                      {errorText(forgetError, language)}
                    </div>{/if}
                  {#if devicesError && devices.length === 0}<div class="inline-error">
                      {t('devicesRefreshFailed')}<button on:click={() => void loadDevices()}
                        >{t('retry')}</button
                      >
                    </div>{/if}
                  {#if devicesStale}<div class="inline-notice">
                      {t('devicesStale')}<button on:click={() => void loadDevices()}
                        >{t('retry')}</button
                      >
                    </div>{/if}
                  <button
                    class="text-button"
                    disabled={devicesRefreshing}
                    on:click={() => void loadDevices()}>{t('refresh')}</button
                  >
                  {#if devicesRefreshing}<div class="inline-notice">
                      {t('devicesRefreshing')}
                    </div>{/if}
                  {#each devices as device (device.id)}<div class="device-row">
                      <span class="device-symbol"><Icon name="monitor" size={20} /></span>
                      <div>
                        <strong
                          >{device.name}
                          {#if device.current}<em>{t('currentDevice')}</em>{/if}</strong
                        ><small
                          >{t(device.revoked_at ? 'revokedAt' : 'lastActive', {
                            time: time(
                              device.revoked_at ?? device.last_seen_at,
                              language,
                              preferences.timeZone,
                            ),
                          })}</small
                        ><small
                          >{t('expiresAt', {
                            time: time(device.expires_at, language, preferences.timeZone),
                          })}</small
                        >
                      </div>
                      <button
                        class="text-button danger"
                        disabled={revoking !== null || forgetting !== null || !!device.revoked_at}
                        on:click={() => void revoke(device.id)}
                        >{device.revoked_at
                          ? t('revoked')
                          : revoking === device.id
                            ? t('processing')
                            : t('revoke')}</button
                      >{#if device.revoked_at && device.can_remove === true}<button
                          class="text-button danger"
                          disabled={revoking !== null || forgetting !== null}
                          on:click={() => void forgetDevice(device)}
                          >{forgetting === device.id ? t('processing') : t('forgetDevice')}</button
                        >{/if}
                    </div>{:else}{#if !devicesError}<div class="settings-empty">
                        {t('noDevices')}
                      </div>{/if}{/each}
                </div>{/if}
            </section>
          {:else if settingsTab === 'sync'}
            {#if shareTarget && !shareTarget.snapshot}
              <ShareDialog
                target={shareTarget}
                paused={!!state?.share_manage_only}
                {language}
                timeZone={preferences.timeZone}
                {notes}
                subtitle={state
                  ? profileLabel(state.profile, t, language, preferences.timeZone)
                  : ''}
                onClose={() => {
                  shareTarget = null;
                  tick().then(() => document.getElementById('space-shares')?.focus());
                }}
              />
            {:else}
              <section data-option="status" data-fallback tabindex="-1">
                <h3>{t('syncDetails')}</h3>
                <dl class="status-details">
                  <dt>{t('currentStatus')}</dt>
                  <dd>{syncLabel}</dd>
                  {#if state?.profile.kind === 'account' && state.attachments?.uploads !== undefined}
                    <dt tabindex="-1" data-option="attachments">{t('attachmentTransfers')}</dt>
                    <dd>
                      {t('attachmentQueue', {
                        uploads: state.attachments.uploads,
                        downloads: state.attachments.downloads ?? 0,
                        stalled: state.attachments.stalled ?? 0,
                      })}
                      {#if state.attachments.insert && state.attachments.downloads}
                        <button
                          class="secondary-button"
                          disabled={busy}
                          on:click={() =>
                            run(async () => {
                              await call({
                                action: 'attachment_retry_downloads',
                                profile_id: state!.profile.id,
                              });
                              await refreshState(true);
                            })}
                        >
                          {t('attachmentRetry')}
                        </button>
                      {/if}
                    </dd>
                  {/if}
                  <dt>{zh ? '待同步' : 'Pending sync'}</dt>
                  <dd>{state?.sync.pending ?? 0}</dd>
                  <dt>{t('lastSync')}</dt>
                  <dd>{time(state?.sync.last_success ?? null, language, preferences.timeZone)}</dd>
                </dl>
                {#if state?.sync.error}<p class="inline-error">
                    {coreErrorText(state.sync.error, language)}
                  </p>{/if}
                {#if state?.profile.kind === 'account' && state.sync.state !== 'auth_required'}
                  <button class="secondary-button" disabled={busy} on:click={() => run(synchronize)}
                    >{t('syncNow')}</button
                  >
                {:else}
                  <button class="text-button" on:click={() => openSettings('accounts', 'auth')}
                    >{categories.accounts[language]}</button
                  >
                {/if}
              </section>
              <section data-option="shares" tabindex="-1">
                <h3>{zh ? '分享' : 'Sharing'}</h3>
                {#if state?.share_session}<section>
                    <button id="space-shares" disabled={busy} on:click={() => openShare(false)}
                      >{t('shareManage')}</button
                    >
                  </section>{:else}
                  <p>
                    {zh
                      ? '请使用已登录的账号空间管理分享。'
                      : 'Switch to a signed-in account to manage shared links.'}
                  </p>
                {/if}
              </section>
            {/if}
          {:else if settingsTab === 'storage'}
            <StorageOverview bind:this={storageOverview} {language} flush={() => editor.flush()} />
            <button
              data-option="clear"
              class="text-button"
              on:click={() => openSettings('updates', 'details')}
              >{zh ? '管理更新包缓存' : 'Manage update cache'}</button
            >
          {:else if settingsTab === 'backup'}
            <StorageBackup {language} flush={() => editor.flush()} />
            <ScheduledBackup {language} />
            <section data-option="zip">
              <Help id="export-help" heading={t('exportSpace')} label={t('helpTitle')}
                >{t('exportHelp')}</Help
              >
              <button
                aria-describedby="export-help-text"
                class="secondary-button"
                disabled={busy || !!bootstrapInfo}
                on:click={() => run(exportNotes)}
                ><Icon name="file-output" size={18} />{t(
                  trash ? 'exportDeleted' : 'exportActive',
                )}</button
              >
              <div class="settings-separator"></div>
            </section>
            <section data-option="copy">
              <Help id="copy-help" heading={t('copySpace')} label={t('helpTitle')}
                >{t('copySpaceHelp')}</Help
              >
              {#if state?.profile.kind === 'account'}<label class="field"
                  >{t('sourceSpace')}<select bind:value={importSource}
                    >{#each state.profiles.filter((p) => p.kind === 'local' || p.kind === 'recovery') as profile (profile.id)}<option
                        value={profile.kind === 'local' ? 'local' : profile.id}
                        >{profileLabel(profile, t, language, preferences.timeZone)}</option
                      >{/each}</select
                  ></label
                >
                <p class="import-target">
                  {t('targetSpace', {
                    name: profileLabel(state.profile, t, language, preferences.timeZone),
                    server: state.profile.server_url ?? '',
                  })}
                </p>
                <button
                  class="secondary-button"
                  disabled={busy || !!bootstrapInfo}
                  aria-describedby="copy-help-text"
                  on:click={() => run(() => importNotes(importSource))}
                  >{t('copyToAccount')}{importSource === 'local' && !bootstrapInfo
                    ? t('noteCountSuffix', { count: state.local_import_count })
                    : ''}</button
                >{:else}<div class="settings-empty">{t('copyNeedAccount')}</div>{/if}
              <div class="settings-separator"></div>
            </section>
          {:else if settingsTab === 'updates'}
            <Updates
              {language}
              linux={!!runtime?.linux}
              {fromSettingsSearch}
              timeZone={preferences.timeZone}
              install={installUpdate}
            />
            <section data-option="tray" tabindex="-1">
              <h3>{zh ? '系统托盘' : 'System tray'}</h3>
              <dl class="status-details">
                <dt>{zh ? '托盘状态' : 'Tray status'}</dt>
                <dd>
                  {runtime?.tray_available ? (zh ? '可用' : 'Available') : t('trayUnavailable')}
                </dd>
                <dt>{t('closeBehavior')}</dt>
                <dd>{runtime?.tray_available ? t('hideAfterSave') : t('quitAfterSave')}</dd>
                <dt>{t('clientVersion')}</dt>
                <dd>{runtime?.version}</dd>
              </dl>
            </section>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}

{#if showImport && state}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        showImport = false;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="import-heading"
      tabindex="-1"
    >
      <span class="import-icon"><Icon name="copy" size={24} /></span>
      <h2 id="import-heading">{t('importTitle')}</h2>
      <p>
        {t('importCount', { count: state.local_import_count })}
        <strong>{profileLabel(state.profile, t, language, preferences.timeZone)}</strong>.
      </p>
      <p class="help-text">
        {t('importHelp', { server: state.profile.server_url ?? '' })}
      </p>
      <div class="dialog-actions">
        <button
          class="secondary-button"
          disabled={busy}
          on:click={() => {
            showImport = false;
          }}>{t('importLater')}</button
        ><button class="primary-button" disabled={busy} on:click={() => run(() => importNotes())}
          >{t('importSubmit', { count: state.local_import_count })}</button
        >
      </div>
      {#if failure}<p class="inline-error">{errorText(failure, language)}</p>{/if}
    </div>
  </div>
{/if}

{#if leaveImages}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        leaveImages = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="leave-images-heading"
      tabindex="-1"
    >
      <h2 id="leave-images-heading">{t('leaveImagesTitle')}</h2>
      <p>{t('leaveImagesHelp', { count: leaveImages.count })}</p>
      <div class="dialog-actions">
        <button
          class="secondary-button"
          on:click={() => {
            leaveImages = null;
          }}>{t('cancel')}</button
        >
        <button class="secondary-button" on:click={() => run(() => resolveLeaveImages(false))}
          >{t('leaveImagesContinue')}</button
        >
        <button class="primary-button" on:click={() => run(() => resolveLeaveImages(true))}
          >{t('exportNotes')}</button
        >
      </div>
    </div>
  </div>
{/if}

{#if imageCopy}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        imageCopy = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="image-copy-heading"
      tabindex="-1"
    >
      <h2 id="image-copy-heading">{t('imageCopyIncomplete')}</h2>
      <p>{t('imageCopyHelp', { notes: imageCopy.ids.length, images: imageCopy.missing })}</p>
      <div class="dialog-actions">
        <button
          class="secondary-button"
          disabled={busy}
          on:click={() => {
            imageCopy = null;
          }}>{t('importLater')}</button
        >
        <button class="primary-button" disabled={busy} on:click={() => run(copyBlockedText)}
          >{t('imageCopyText')}</button
        >
      </div>
      {#if failure}<p class="inline-error">{errorText(failure, language)}</p>{/if}
    </div>
  </div>
{/if}

{#if markdownConfirmProfile}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        markdownConfirmProfile = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="markdown-heading"
      tabindex="-1"
    >
      <span class="import-icon"><Icon name="file-input" size={24} /></span>
      <h2 id="markdown-heading">{t('importNote')}</h2>
      <p>
        <strong>{profileLabel(markdownConfirmProfile, t, language, preferences.timeZone)}</strong>
      </p>
      <p class="help-text">{t('importFileRequirement')}</p>
      {#if markdownConfirmProfile.kind === 'account'}
        <p class="help-text">{t('importCloud')}</p>
      {/if}
      <div class="dialog-actions">
        <button
          class="secondary-button"
          disabled={busy}
          on:click={() => {
            markdownConfirmProfile = null;
          }}>{t('cancel')}</button
        >
        <button
          class="primary-button"
          disabled={busy}
          on:click={() => {
            const target = markdownConfirmProfile;
            markdownConfirmProfile = null;
            void run(async () => {
              if (target?.id !== state?.profile.id) throw new LocalizedError('profileChanged');
              await importMarkdown(true);
            });
          }}>{t('chooseImportFile')}</button
        >
      </div>
    </div>
  </div>
{/if}

{#if purgeConfirmation}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        purgeConfirmation = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="purge-heading"
      tabindex="-1"
    >
      <h2 id="purge-heading">{t('purgeConfirm')}</h2>
      <p>{t('purgeHelp')}</p>
      <div class="dialog-actions">
        <button
          class="secondary-button"
          disabled={busy}
          on:click={() => {
            purgeConfirmation = null;
          }}>{t('cancel')}</button
        >
        <button class="danger destructive-solid" disabled={busy} on:click={() => run(confirmPurge)}
          ><Icon name="trash-2" size={18} />{t('purgeNote')}</button
        >
      </div>
      {#if failure}<p class="inline-error">{errorText(failure, language)}</p>{/if}
    </div>
  </div>
{/if}

{#if shareTarget?.snapshot}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog share-sheet"
      use:modal={() => {
        shareTarget = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="share-heading"
      tabindex="-1"
    >
      <ShareDialog
        target={shareTarget}
        snapshot={shareTarget.snapshot}
        paused={!!state?.share_manage_only}
        issue={shareIssue(shareTarget, editor, state?.sync)}
        refreshNote={() => refreshState(true)}
        {language}
        timeZone={preferences.timeZone}
        {notes}
        onClose={() => {
          shareTarget = null;
        }}
      />
    </div>
  </div>
{/if}

{#if purgeBatchConfirmation}
  <div class="modal-backdrop" role="presentation">
    <div
      class="import-dialog"
      use:modal={() => {
        purgeBatchConfirmation = null;
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby="purge-batch-heading"
      tabindex="-1"
    >
      <h2 id="purge-batch-heading">
        {t('purgeConfirmBatch', {
          count: purgeBatchConfirmation.items.length,
        })}
      </h2>
      <p>{t('purgeHelpBatch')}</p>
      <div class="dialog-actions">
        <button
          class="secondary-button"
          disabled={busy}
          on:click={() => {
            purgeBatchConfirmation = null;
          }}>{t('cancel')}</button
        >
        <button
          class="danger destructive-solid"
          disabled={busy}
          on:click={() => run(confirmBatchPurge)}
          ><Icon name="trash-2" size={18} />{t('purgeNote')}</button
        >
      </div>
      {#if failure}<p class="inline-error">{errorText(failure, language)}</p>{/if}
    </div>
  </div>
{/if}

{#if undoGroup}
  <div
    class="trash-snackbar"
    role="status"
    on:mouseenter={() => clearTimeout(undoTimer)}
    on:focusin={() => clearTimeout(undoTimer)}
    on:mouseleave={(event) => {
      if (!event.currentTarget.contains(document.activeElement)) restartUndoTimer();
    }}
    on:focusout={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) restartUndoTimer();
    }}
  >
    <span class="snackbar-mark" aria-hidden="true"><Icon name="check" size={18} /></span>
    <span class="snackbar-message"
      >{t(undoGroup.deleted ? 'restoredNotice' : 'trashNotice', {
        total: undoGroup.notes.length,
      })}</span
    >
    <button
      class="snackbar-undo"
      disabled={busy}
      aria-label={t('undoTrash')}
      on:click={() => run(undoTrash)}><Icon name="rotate-ccw" size={15} />{t('undoShort')}</button
    >
    <button class="snackbar-dismiss" aria-label={t('dismiss')} on:click={clearUndo}
      ><Icon name="x" size={16} /></button
    >
  </div>
{/if}
