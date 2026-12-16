<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import type { EditorView } from '@codemirror/view';
  import { isolateHistory } from '@codemirror/commands';
  import { installImageDrop, MAX_IMAGE_BATCH } from '../../desktop/src/lib/image-drop';
  import Editor from '../../desktop/src/Editor.svelte';
  import Icon from '../../desktop/src/Icon.svelte';
  import { describePreview } from '../../desktop/src/lib/attachment-preview';
  import { imageActions } from '../../desktop/src/lib/image-actions';
  import { browserPictures } from './browser-pictures';
  import type { CodeHighlights } from '../../desktop/src/lib/code-highlights';
  import { locateHeadings, type Heading } from '../../desktop/src/lib/headings';
  import { createTranslator, type Language } from '../../desktop/src/lib/i18n';
  import { renderMarkdown } from '../../desktop/src/lib/markdown';
  import { toggledTask } from '../../desktop/src/lib/preview-state';
  import type { Preferences } from '../../desktop/src/lib/preferences';
  import { splitScroll } from '../../desktop/src/lib/split-scroll';
  import type { EditorFindApi } from '../../desktop/src/lib/types';
  import { privateImage, type ImageInput } from './browser-images';

  export let value: string;
  export let title: string;
  export let language: Language;
  export let preferences: Preferences;
  export let readOnly = false;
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
  $: mode = preferences.editorMode;
  $: outline = preferences.outlineVisible ? locateHeadings(value) : [];
  $: if (value !== displayedSource) {
    displayedSource = value;
    titleVersion += 1;
  }
  $: scheduleHighlight(value, composing);
  $: colors = syntax?.source === value ? syntax.colors : undefined;
  $: previewHtml = renderMarkdown(
    value,
    !readOnly,
    String(titleVersion),
    language,
    colors,
    [],
    allowImages ? resolveImage : undefined,
  );

  function resolveImage(destination: string, alt: string) {
    const image = privateImage(destination);
    return image && { ...image, alt, url: image.digest };
  }

  function scheduleHighlight(source: string, composingNow: boolean): void {
    clearTimeout(timer);
    if (composingNow || !/[`~]{3}/.test(source)) return;
    timer = setTimeout(async () => {
      try {
        const { highlightFences } = await import('./browser-highlights');
        if (source === value && !composing) syntax = { source, colors: highlightFences(source) };
      } catch {
        if (source === value) syntax = { source, colors: undefined };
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

  onMount(() => {
    if (preview && initialPosition?.previewTop !== undefined)
      preview.scrollTop = initialPosition.previewTop;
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
    if (mode === 'preview') onPreference('editorMode', 'source');
    await tick();
    view?.focus();
  }

  export async function findTerm(term = '', replace = false): Promise<void> {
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
    if (changed !== null) onChange(changed);
  }

  function jumpTo(heading: Heading): void {
    if (mode !== 'preview') outlineApi?.jump(heading.line);
    if (mode !== 'source') {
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
    stamp: { markup: string; session: string; serial: number },
  ) {
    let scanner: IntersectionObserver | undefined;
    let abort = new AbortController();
    const rendered = new Map<HTMLElement, string>();
    const visible = new Set<HTMLElement>();
    const failed = new Set<HTMLElement>();
    let active: HTMLElement | undefined;
    let frame = 0;

    function remove(target: HTMLElement): void {
      const url = rendered.get(target);
      if (url) URL.revokeObjectURL(url);
      rendered.delete(target);
      previewFiles.delete(target);
      target.querySelector('img')?.remove();
      target.classList.remove('attachment-ready');
    }

    function pump(): void {
      if (active || abort.signal.aborted) return;
      const target = [...visible].find((item) => !rendered.has(item) && !failed.has(item));
      if (!target || rendered.size >= 4) return;
      const digest = target.dataset.attachmentUrl ?? '';
      if (!/^[a-f0-9]{64}$/.test(digest)) return;
      active = target;
      const signal = abort.signal;
      void fetchImage(digest, signal)
        .then((blob) => {
          if (signal.aborted || !visible.has(target) || !node.contains(target)) return;
          const image = document.createElement('img');
          const url = URL.createObjectURL(blob);
          image.className = 'attachment-image-content';
          rendered.set(target, url);
          image.onload = () => {
            if (signal.aborted || rendered.get(target) !== url) return;
            describePreview(image, target);
            previewFiles.set(target, blob);
            target.classList.add('attachment-ready');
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
        })
        .finally(() => {
          if (signal.aborted) return;
          active = undefined;
          pump();
        });
    }

    function mount(): void {
      reset();
      abort = new AbortController();
      frame = requestAnimationFrame(() => {
        const images = Array.from(node.querySelectorAll<HTMLElement>('[data-attachment-url]'));
        if (!('IntersectionObserver' in window)) return;
        scanner = new IntersectionObserver(
          (events) => {
            for (const event of events) {
              const target = event.target as HTMLElement;
              if (event.isIntersecting) visible.add(target);
              else {
                visible.delete(target);
                remove(target);
              }
            }
            pump();
          },
          { root: node },
        );
        for (const image of images) scanner.observe(image);
      });
    }

    function retry(event: Event): void {
      const target =
        event.target instanceof Element &&
        event.target.closest<HTMLElement>('[data-attachment-url]');
      if (target && failed.delete(target)) target.classList.remove('attachment-failed');
      if (target && !rendered.has(target)) visible.add(target);
      pump();
    }

    function reset(): void {
      cancelAnimationFrame(frame);
      scanner?.disconnect();
      abort.abort();
      active = undefined;
      for (const target of rendered.keys()) remove(target);
      visible.clear();
      failed.clear();
    }

    node.addEventListener('click', retry);
    node.addEventListener('click', clickPreview);
    mount();
    return {
      update(next: typeof stamp) {
        if (
          next.markup !== stamp.markup ||
          next.serial !== stamp.serial ||
          next.session !== stamp.session
        )
          mount();
        stamp = next;
      },
      destroy() {
        node.removeEventListener('click', retry);
        node.removeEventListener('click', clickPreview);
        reset();
      },
    };
  }

  onDestroy(() => clearTimeout(timer));
</script>

<div class="workbook">
  <div class="sheet-toolbar" aria-label={t('editorMode')}>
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
        on:click={() => onPreference('editorMode', 'preview')}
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
    <div class="sheet-tools">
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
  <div class="sheet-body" class:has-outline={preferences.outlineVisible}>
    <div
      class="sheet-panes"
      class:split={mode === 'split'}
      use:splitScroll={{
        enabled: mode === 'split' && preferences.splitScrollSync,
        view,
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
          lintEnabled={preferences.markdownLintEnabled}
          onPasteImage={allowImages && canUploadImages ? sendImage : undefined}
        />
      </div>
      {#if mode !== 'source'}
        <div
          class="preview-pane"
          data-testid="note-preview"
          bind:this={preview}
          use:previewImages={{ markup: previewHtml, serial: imageSerial, session: imageSession }}
          use:imageActions={{
            provider: pictures,
            language,
            snapshot: `${titleVersion}-${imageSerial}-${imageSession}`,
            markup: previewHtml,
            enabled: allowImages,
          }}
        >
          <article class="markdown-preview" aria-label={title}>
            {#if value.trim()}
              {@html previewHtml}
            {:else}
              <p class="quiet">{t('previewEmptyTitle')}</p>
            {/if}
          </article>
        </div>
      {/if}
    </div>
    {#if preferences.outlineVisible}
      <aside class="outline" aria-label={t('outlineTitle')}>
        <h3>{t('outlineTitle')}</h3>
        {#each outline as heading (heading.offset)}
          <button
            type="button"
            class="outline-heading"
            style:--outline-level={heading.level}
            on:click={() => jumpTo(heading)}>{heading.label}</button
          >
        {:else}
          <p class="quiet">{t('outlineEmpty')}</p>
        {/each}
      </aside>
    {/if}
  </div>
</div>
