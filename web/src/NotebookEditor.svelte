<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import PreviewFind from '../../desktop/src/PreviewFind.svelte';
  import { previewSelection } from '../../desktop/src/lib/preview-selection';
  import type { EditorView } from '@codemirror/view';
  import { isolateHistory } from '@codemirror/commands';
  import { installImageDrop, MAX_IMAGE_BATCH } from '../../desktop/src/lib/image-drop';
  import Editor from '../../desktop/src/Editor.svelte';
  import Icon from '../../desktop/src/Icon.svelte';
  import { admitPreview, describePreview } from '../../desktop/src/lib/attachment-preview';
  import { imageActions } from '../../desktop/src/lib/image-actions';
  import { browserPictures } from './browser-pictures';
  import type { CodeHighlights } from '../../desktop/src/lib/code-highlights';
  import type { Heading } from '../../desktop/src/lib/headings';
  import { createTranslator, type Language } from '../../desktop/src/lib/i18n';
  import { isLargeNote } from '../../desktop/src/lib/note-size';
  import { ProjectionController, type DisplayedDocument } from '../../desktop/src/lib/projection-controller';
  import { escapeHtml, type PreviewBlock } from '../../desktop/src/lib/markdown';
  import { patchPreview } from '../../desktop/src/lib/preview-patch';
  import { previewQueue } from '../../desktop/src/lib/preview-queue';
  import { toggledTask } from '../../desktop/src/lib/preview-state';
  import type { Preferences } from '../../desktop/src/lib/preferences';
  import OutlineList from '../../desktop/src/OutlineList.svelte';
  import { splitScroll } from '../../desktop/src/lib/split-scroll';
  import type { EditorFindApi } from '../../desktop/src/lib/types';
  import type { ImageInput } from './browser-images';

  export let value: string;
  export let title: string;
  export let language: Language;
  export let preferences: Preferences;
  export let readOnly = false;
  export let deleted = false;
  export let copySource: () => void;
  let previewFind: PreviewFind | undefined;
  export let composing = false;
  export let allowImages = false;
  export let canUploadImages = false;
  export let onChange: (source: string) => void;
  export let onBlur: () => void;
  export let onComposition: (active: boolean) => void;
  export let onPreference: <K extends keyof Preferences>(key: K, value: Preferences[K]) => void;
  export let onImage: (file: ImageInput, source: string, from: number, to: number) => void;
  export let fetchImage: (digest: string, signal: AbortSignal) => Promise<Blob>;
  export let imageSerial = 0;
  export let imageSession: string;

  const previewFiles = new WeakMap<HTMLElement, Blob>();
  const pictures = browserPictures(
    previewFiles,
    (digest, signal) => fetchImage(digest, signal),
    () => imageSession,
  );

  let view: EditorView | undefined;
  let outlineApi: { jump: (line: number) => void } | undefined;
  let findApi: EditorFindApi | undefined;
  let filePicker: HTMLInputElement;
  let imageSelection: { source: string; from: number; to: number } | null = null;
  let preview: HTMLElement;
  let timer: ReturnType<typeof setTimeout>;
  let titleVersion = 0;
  let displayedSource = '';
  let syntax: { source: string; colors: CodeHighlights | undefined } | undefined;
  $: t = createTranslator(language);
  $: mode = deleted ? 'preview' : preferences.editorMode;
  $: if (value !== displayedSource) {
    displayedSource = value;
    titleVersion += 1;
  }
  $: scheduleHighlight(value, composing);
  $: colors = syntax?.source === value ? syntax.colors : undefined;
  type Painting = { source: string; version: number; session: string };
  let painted: Painting | undefined;
  let taskEdit: string | undefined;
  const rendering = previewQueue<Painting>((snapshot) => (painted = snapshot));
  $: rendering.submit(
    {source: value, version: titleVersion, session: imageSession},
    JSON.stringify([imageSession, mode]),
    composing,
    mode === 'preview' || !value || taskEdit === value ||
      (mode === 'source' && (!preferences.outlineVisible || !isLargeNote(value))),
  );
  let displayed: DisplayedDocument | null = null;
  const projection = new ProjectionController(frame => (displayed = frame));
  $: ticket = projection.submit(
    JSON.stringify([imageSession, mode, allowImages, readOnly]),
    !painted || painted.session !== imageSession || (mode === 'source' && !preferences.outlineVisible)
      ? null : {
        source: painted.source,
        version: String(painted.version),
        language,
        interactive: !readOnly,
        preview: mode !== 'source',
        outline: preferences.outlineVisible,
        webImages: allowImages,
        highlights: syntax?.source === painted.source ? syntax.colors : undefined,
      },
  );
  $: outline = displayed?.headings ?? [];
  $: freshPreview = displayed?.ticket === ticket && painted?.version === titleVersion &&
    painted?.session === imageSession && !composing;
  $: previewHtml = mode === 'source' || !painted || painted.session !== imageSession
    ? ''
    : !painted.source.trim() ? `<p class="quiet">${escapeHtml(t('previewEmptyTitle'))}</p>`
    : displayed?.markup ?? '';

  function scheduleHighlight(source: string, composingNow: boolean): void {
    clearTimeout(timer);
    if (composingNow || isLargeNote(source) || !/[`~]{3}/.test(source)) return;
    timer = setTimeout(async () => {
      try {
        const { highlightFences } = await import('./browser-highlights');
        if (source === value && !composing) {
          const colors = highlightFences(source);
          if (colors?.blocks.length || colors?.source_spans.length) syntax = { source, colors };
        }
      } catch {
        // Optional highlighting must not trigger a second uncolored render.
      }
    }, 180);
  }

  export function capturePosition() {
    if (!view || composing || view.compositionStarted) return;
    const sourceVisible = view.scrollDOM.clientHeight > 0;
    if (!sourceVisible && !preview?.clientHeight) return;
    return {
      selection: view.state.selection,
      top: view.scrollDOM.scrollTop,
      scroll: sourceVisible ? view.scrollSnapshot() : undefined,
      previewTop: preview?.scrollTop,
    };
  }

  export let initialPosition: ReturnType<typeof capturePosition> = undefined;

  // A long preview may still be empty on mount. Wait for its DOM and
  // never override an intervening wheel, pointer or keyboard gesture.
  let pendingTop = initialPosition?.previewTop;
  function cancelRestore() {
    pendingTop = undefined;
  }
  function restoreGestures(node: HTMLElement) {
    const events = ['pointerdown', 'wheel', 'keydown', 'touchstart'];
    for (const event of events) node.addEventListener(event, cancelRestore, { passive: true });
    return {
      destroy() {
        for (const event of events) node.removeEventListener(event, cancelRestore);
      },
    };
  }
  $: if (preview && freshPreview && pendingTop !== undefined) restorePreview(preview);
  async function restorePreview(element: HTMLElement) {
    await tick();
    if (pendingTop === undefined || !freshPreview || preview !== element || !element.isConnected) return;
    element.scrollTop = pendingTop;
    cancelRestore();
  }

  onMount(() => {
    const drop = installImageDrop(
      () =>
        allowImages &&
        canUploadImages &&
        !readOnly &&
        !composing &&
        !view?.compositionStarted &&
        mode !== 'preview'
          ? view
          : undefined,
      (files, at, error) => {
        if (files && 'token' in files) return;
        sendImage(error === 'ATTACHMENT_BATCH_LIMIT' ? error : files, {
          source: value,
          from: at,
          to: at,
        });
      },
      () => false,
      () => titleVersion,
    );
    return drop.stop;
  });

  export async function focusEditor(): Promise<void> {
    if (deleted) {
      preview?.focus({ preventScroll: true });
      return;
    }
    if (mode === 'preview') onPreference('editorMode', 'source');
    await tick();
    view?.focus();
  }

  export async function findTerm(term = '', replace = false): Promise<void> {
    if (deleted) {
      await previewFind?.open(term || undefined);
      return;
    }
    if (mode === 'preview') onPreference('editorMode', 'source');
    await tick();
    if (term) findApi?.run(term);
    else findApi?.open(replace);
  }

  function selection() {
    const current = view?.state.selection.main;
    return { source: value, from: current?.from ?? value.length, to: current?.to ?? value.length };
  }

  function chooseImage(): void {
    imageSelection = selection();
    filePicker.click();
  }

  /** Commit all references through the same user edit, isolated from adjacent typing. */
  export function insertImages(source: string, from: number, to: number, text: string): boolean {
    if (
      !view ||
      view.state.doc.toString() !== source ||
      readOnly ||
      composing ||
      view.compositionStarted ||
      !allowImages ||
      mode === 'preview'
    )
      return false;
    view.dispatch({
      changes: { from, to, insert: text },
      selection: { anchor: from + text.length },
      annotations: isolateHistory.of('full'),
      userEvent: 'input.image',
      scrollIntoView: true,
    });
    view.focus();
    return true;
  }

  function sendImage(file: ImageInput, anchor = selection()): void {
    if (canUploadImages && !readOnly && !composing)
      onImage(file, anchor.source, anchor.from, anchor.to);
  }

  function selectedFile(): void {
    const files = filePicker.files;
    if (files?.length && imageSelection)
      sendImage(
        files.length > MAX_IMAGE_BATCH ? 'ATTACHMENT_BATCH_LIMIT' : Array.from(files),
        imageSelection,
      );
    filePicker.value = '';
    imageSelection = null;
  }

  function clickPreview(event: MouseEvent): void {
    if (!freshPreview) {
      event.preventDefault();
      return;
    }
    if (!(event.target instanceof Element)) return;
    const link = event.target.closest<HTMLAnchorElement>('a[href]');
    if (link) {
      event.preventDefault();
      window.open(link.href, '_blank', 'noopener,noreferrer');
      return;
    }
    const task = event.target.closest<HTMLButtonElement>('button[data-task-line]');
    if (!task || readOnly || composing || task.dataset.previewVersion !== String(titleVersion))
      return;
    const line = Number(task.dataset.taskLine);
    const checked = task.getAttribute('aria-checked');
    if (checked !== 'true' && checked !== 'false') return;
    const changed = toggledTask(value, line, checked === 'true');
    if (changed !== null) {
      taskEdit = changed;
      onChange(changed);
    }
  }

  function jumpTo(heading: Heading): void {
    if (!freshPreview || !outline.includes(heading)) return;
    if (mode !== 'preview') outlineApi?.jump(heading.line);
    if (mode === 'preview') {
      const elements = preview?.querySelectorAll<HTMLElement>('[data-source-from]');
      const block = Array.from(elements ?? []).find(
        (node) =>
          Number(node.dataset.sourceFrom) <= heading.offset &&
          Number(node.dataset.sourceTo) > heading.offset,
      );
      block?.scrollIntoView({ block: 'start' });
    }
  }

  function previewImages(
    node: HTMLElement,
    stamp: { markup: string; session: string; serial: number; blocks?: PreviewBlock[] },
  ) {
    let scanner: IntersectionObserver | undefined;
    let abort = new AbortController();
    const rendered = new Map<HTMLElement, string>();
    const visible = new Set<HTMLElement>();
    const failed = new Set<HTMLElement>();
    let active: { target: HTMLElement; request: AbortController } | undefined;
    let requested: HTMLElement | undefined;
    const observed = new Set<HTMLElement>();
    // A linked scroll can move an image out and back during layout. Keep only
    // decoded occurrences for a short grace period, within the same budget.
    const cooling = new Map<HTMLElement, ReturnType<typeof setTimeout>>();
    function retain(target: HTMLElement) {
      clearTimeout(cooling.get(target));
      cooling.delete(target);
    }

    function remove(target: HTMLElement): void {
      retain(target);
      if (active?.target === target) {
        active.request.abort();
        active = undefined;
      }
      const url = rendered.get(target);
      if (url) URL.revokeObjectURL(url);
      rendered.delete(target);
      previewFiles.delete(target);
      target.querySelector('img')?.remove();
      target.classList.remove('attachment-ready');
    }

    function pump(): void {
      if (active || abort.signal.aborted) return;
      const priority = requested;
      requested = undefined;
      const target =
        priority && visible.has(priority) && !rendered.has(priority)
          ? priority
          : [...visible].find((item) => !rendered.has(item) && !failed.has(item));
      if (!target) return;
      while (!admitPreview(rendered.keys(), remove, false, previewFiles)) {
        const idle = cooling.keys().next().value;
        if (idle) remove(idle);
        else {
          if (target !== priority || !admitPreview(rendered.keys(), remove, true, previewFiles)) return;
          break;
        }
      }
      const digest = target.dataset.attachmentUrl ?? '';
      if (!/^[a-f0-9]{64}$/.test(digest)) return;
      const request = new AbortController();
      active = { target, request };
      const signal = request.signal;
      function complete() {
        if (active?.request !== request) return;
        active = undefined;
        pump();
      }
      void fetchImage(digest, signal)
        .then((blob) => {
          if (signal.aborted || !visible.has(target) || !node.contains(target)) return complete();
          const image = document.createElement('img');
          const url = URL.createObjectURL(blob);
          image.className = 'attachment-image-content';
          rendered.set(target, url);
          image.onload = () => {
            if (signal.aborted || rendered.get(target) !== url) return;
            if (target.hasAttribute('data-unknown-size') && image.naturalWidth && image.naturalHeight) {
              target.style.setProperty('--image-width', Math.min(2048, image.naturalWidth) + 'px');
              target.style.setProperty('--image-ratio', image.naturalWidth + '/' + image.naturalHeight);
            }
            describePreview(image, target);
            previewFiles.set(target, blob);
            target.classList.add('attachment-ready');
            complete();
          };
          image.addEventListener(
            'error',
            () => {
              if (signal.aborted || rendered.get(target) !== url) return;
              remove(target);
              failed.add(target);
              target.classList.add('attachment-failed');
              pump();
            },
            { once: true },
          );
          target.append(image);
          image.src = url;
        })
        .catch(() => {
          if (signal.aborted) return;
          failed.add(target);
          target.classList.add('attachment-failed');
          complete();
        });
    }

    function reconcile(): void {
      // Forget detached occurrences, but preserve the decoder, Blob URL and
      // observer for each surviving image, including duplicates.
      for (const target of observed) {
        if (node.contains(target)) continue;
        scanner?.unobserve(target);
        visible.delete(target);
        failed.delete(target);
        observed.delete(target);
        remove(target);
      }
      if (!('IntersectionObserver' in window)) return;
      const signal = abort.signal;
      scanner ??= new IntersectionObserver(
        (events) => {
          if (signal.aborted) return;
          for (const event of events) {
            const target = event.target as HTMLElement;
            if (!observed.has(target)) continue;
            if (event.isIntersecting) {
              retain(target);
              visible.add(target);
            } else {
              visible.delete(target);
              if (rendered.has(target) && active?.target !== target) {
                retain(target);
                cooling.set(target, setTimeout(() => {
                  if (!visible.has(target)) remove(target);
                  else retain(target);
                }, 650));
              } else remove(target);
            }
          }
          pump();
        },
        { root: node.closest('.preview-pane') },
      );
      for (const target of node.querySelectorAll<HTMLElement>('[data-attachment-url]')) {
        if (!observed.has(target)) {
          observed.add(target);
          scanner.observe(target);
        }
      }
      pump();
    }

    function retry(event: Event): void {
      if (!freshPreview) return;
      const target =
        event.target instanceof Element &&
        event.target.closest<HTMLElement>('[data-attachment-url]');
      if (target && failed.delete(target)) target.classList.remove('attachment-failed');
      if (target && !rendered.has(target)) {
        retain(target);
        visible.add(target);
        if (active?.target !== target) requested = target;
      }
      pump();
    }

    function reset(): void {
      scanner?.disconnect();
      scanner = undefined;
      observed.clear();
      abort.abort();
      active?.request.abort();
      active = undefined;
      requested = undefined;
      for (const target of rendered.keys()) remove(target);
      for (const target of cooling.keys()) retain(target);
      visible.clear();
      failed.clear();
    }

    node.addEventListener('click', retry);
    node.addEventListener('click', clickPreview);
    node.innerHTML = stamp.markup;
    reconcile();
    return {
      update(next: typeof stamp) {
        if (next.session !== stamp.session) {
          reset();
          abort = new AbortController();
          node.innerHTML = next.markup;
        } else if (next.markup !== stamp.markup) {
          patchPreview(node, next.markup, stamp.blocks, next.blocks);
        }
        if (next.serial !== stamp.serial) {
          for (const target of failed) target.classList.remove('attachment-failed');
          failed.clear();
        }
        reconcile();
        stamp = next;
      },
      destroy() {
        node.removeEventListener('click', retry);
        node.removeEventListener('click', clickPreview);
        reset();
      },
    };
  }

  onDestroy(() => {
    rendering.cancel();
    projection.destroy();
    clearTimeout(timer);
  });
</script>

<div class="workbook">
  <div class="sheet-toolbar" aria-label={t('editorMode')}>
    {#if !deleted}
    <div class="mode-switch">
      <button
        type="button"
        class:chosen={mode === 'source'}
        aria-pressed={mode === 'source'}
        on:click={() => onPreference('editorMode', 'source')}
        ><Icon name="pencil" size={16} />{t('source')}</button
      >
      <button
        type="button"
        data-testid="preview-mode"
        class:chosen={mode === 'preview'}
        aria-pressed={mode === 'preview'}
        on:click={async () => {
          onPreference('editorMode', 'preview');
          await tick();
          preview?.focus({ preventScroll: true });
        }}
        ><Icon name="eye" size={17} />{t('preview')}</button
      >
      <button
        type="button"
        class="split-button"
        class:chosen={mode === 'split'}
        aria-pressed={mode === 'split'}
        on:click={() => onPreference('editorMode', 'split')}
        ><Icon name="columns-2" size={17} />{t('split')}</button
      >
    </div>
    {/if}
    <div class="sheet-tools">
      {#if mode === 'split'}
        <button
          class="icon-button"
          class:chosen={preferences.splitScrollSync}
          type="button"
          title={t('splitScrollSync')}
          aria-label={t('splitScrollSync')}
          aria-pressed={preferences.splitScrollSync}
          on:click={() => onPreference('splitScrollSync', !preferences.splitScrollSync)}
          ><Icon name="arrow-down-up" size={18} /></button
        >
      {/if}
      <button
        class="icon-button"
        type="button"
        title={t('searchCurrent')}
        aria-label={t('searchCurrent')}
        on:click={() => void findTerm()}><Icon name="search" size={18} /></button
      >
      <button
        class="icon-button"
        type="button"
        title={t('outlineTitle')}
        aria-label={t('outlineTitle')}
        aria-pressed={preferences.outlineVisible}
        on:click={() => onPreference('outlineVisible', !preferences.outlineVisible)}
        ><Icon name="table-of-contents" size={19} /></button
      >
      {#if !readOnly && allowImages}
        <button
          class="icon-button"
          data-testid="attach-image"
          type="button"
          title={t('attachmentInsert')}
          aria-label={t('attachmentInsert')}
          disabled={!canUploadImages || composing || mode === 'preview'}
          on:click={chooseImage}
        >
          <svg
            viewBox="0 0 24 24"
            width="19"
            height="19"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            ><rect x="3" y="4" width="18" height="16" rx="2" /><circle
              cx="8.5"
              cy="9"
              r="1.5"
            /><path d="m21 16-5-6L6 20" /></svg
          >
        </button>
      {/if}
      <input
        bind:this={filePicker}
        on:change={selectedFile}
        type="file"
        accept="image/png,image/jpeg"
        multiple
        hidden
      />
    </div>
  </div>
  {#if deleted}
    <PreviewFind bind:this={previewFind} pane={preview} source={value} {language} {copySource} />
  {/if}
  <div class="sheet-body" class:has-outline={preferences.outlineVisible}>
    <div
      class="sheet-panes"
      class:split={mode === 'split'}
      use:splitScroll={{
        enabled: mode === 'split' && preferences.splitScrollSync && freshPreview,
        view,
        documentKey: imageSession,
        version: String(titleVersion),
      }}
    >
      <div
        class="source-pane"
        data-testid="editor-source"
        hidden={mode === 'preview'}
        aria-label={t('source')}
      >
        <Editor
          {initialPosition}
          {language}
          {value}
          highlights={colors}
          readonly={readOnly}
          {composing}
          onEdit={onChange}
          {onBlur}
          {onComposition}
          onView={(next) => (view = next)}
          onFindApi={(next) => (findApi = next)}
          onOutlineApi={(next) => (outlineApi = next)}
          lintEnabled={preferences.markdownLintEnabled && !deleted}
          onPasteImage={!readOnly && allowImages && canUploadImages ? sendImage : undefined}
        />
      </div>
      {#if mode !== 'source'}
        <div
          class="preview-pane"
          data-testid="note-preview"
          bind:this={preview}
          use:restoreGestures
          role="region"
          aria-label={t('safePreview')}
          use:previewSelection={{ mode, empty: !value.trim(), imageLabel: t('imageLabel') }}
          use:imageActions={{
            provider: pictures,
            language,
            snapshot: `${titleVersion}-${imageSerial}-${imageSession}`,
            markup: previewHtml,
            enabled: allowImages && freshPreview,
          }}
        >
          <article class="markdown-preview" aria-label={title}
            use:previewImages={{ markup: previewHtml, serial: imageSerial, session: imageSession, blocks: displayed?.blocks }}
          >
          </article>
        </div>
      {/if}
    </div>
    {#if preferences.outlineVisible}
      <aside class="outline" aria-busy={!freshPreview} aria-label={t('outlineTitle')}>
        <h3>{t('outlineTitle')}</h3>
        {#if outline.length}
          {#key imageSession}
            <OutlineList web headings={outline} {language} disabled={!freshPreview} jump={jumpTo}
              view={mode === 'preview' ? undefined : view} preview={mode === 'preview' ? preview : undefined} />
          {/key}
        {:else}
          <p class="quiet">{freshPreview ? t('outlineEmpty') : t('bootstrapPreparing')}</p>
        {/if}
      </aside>
    {/if}
  </div>
</div>
