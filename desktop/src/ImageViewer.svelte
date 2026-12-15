<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { createTranslator, type Language } from './lib/i18n';
  import { imageDialog } from './lib/image-dialog';
  import { imageGestures } from './lib/image-gestures';
  import {
    constrain,
    fit,
    fitScale,
    nextScale,
    zoom,
    type Frame,
    type Occurrence,
    type Picture,
    type PictureProvider,
    type Point,
    type View,
  } from './lib/image-viewer';

  export let language: Language;
  export let provider: PictureProvider;
  export let sequence: Occurrence[];
  export let initial: number;
  export let context: Point | undefined;
  export let close: () => void;

  const t = createTranslator(language);
  const saveLabel = t(provider.picker ? 'imageSave' : 'imageDownload');
  const multi = sequence.length > 1;

  let index = initial;
  let fullscreen = !context;
  let menu = context;
  let info = false;
  let busy = false;
  let hidden = false;
  let failure = false;
  let picture: Picture | undefined;
  let decoded = false;
  let frame: Frame | undefined;
  let view: View | undefined;
  let width = 0;
  let height = 0;
  let job = new AbortController();
  let feedback = '';
  let fallback = false;
  let feedbackTimer: ReturnType<typeof setTimeout>;
  let zoomTimer: ReturnType<typeof setTimeout>;
  let announce = '';

  $: item = sequence[index];
  $: position = index + 1 + ' / ' + sequence.length;
  $: ready = !!(picture && decoded);
  $: percent = view ? Math.round(view.scale * 100) + '%' : '';
  $: if (percent) announceZoom(percent);
  $: resize(width, height, picture);

  function announceZoom(value: string) {
    clearTimeout(zoomTimer);
    zoomTimer = setTimeout(() => (announce = value), 300);
  }

  function resize(w: number, h: number, image: Picture | undefined) {
    if (!w || !h || !image) return;
    frame = { image, canvas: { width: w, height: h } };
    view = !view || view.fit ? fit(frame) : constrain(frame, view);
  }

  function sizeText(bytes: number) {
    const exact = t('imageBytes', { size: bytes.toLocaleString(language) });
    if (bytes < 1000) return exact;
    const human =
      bytes < 1e6 ? (bytes / 1000).toFixed(1) + ' KB' : (bytes / 1e6).toFixed(1) + ' MB';
    return language === 'zh-CN' ? human + '（' + exact + '）' : human + ' (' + exact + ')';
  }

  function release() {
    job.abort();
    picture?.release?.();
    picture = frame = view = undefined;
    feedback = announce = '';
    clearTimeout(feedbackTimer);
    clearTimeout(zoomTimer);
  }

  async function load(target: number) {
    if (busy || target < 0 || target >= sequence.length) return;
    release();
    job = new AbortController();
    const { signal } = job;
    index = target;
    failure = decoded = hidden = fallback = info = false;
    try {
      const loaded = await provider.load(sequence[target], signal);
      if (signal.aborted) return loaded.release?.();
      picture = loaded;
      // A direct context action comes from an already decoded preview.
      decoded = !fullscreen;
    } catch {
      if (!signal.aborted) failure = true;
    }
  }

  function imageLoaded(event: Event, current: Picture) {
    if (current !== picture) return;
    const image = event.target as HTMLImageElement;
    if (image.naturalWidth !== picture.width || image.naturalHeight !== picture.height) {
      imageFailed(current);
      return;
    }
    decoded = true;
  }

  function imageFailed(current: Picture) {
    if (current !== picture) return;
    release();
    failure = true;
  }

  function adjust(direction: number) {
    if (!frame || !view) return;
    const scale = nextScale(frame, view.scale, direction);
    view = scale === fitScale(frame) ? fit(frame) : zoom(frame, view, scale);
  }

  function reset(actual: boolean) {
    if (frame && view) view = actual ? zoom(frame, view, 1) : fit(frame);
  }

  function navigate(direction: number) {
    if (!menu && !info) void load(index + direction);
  }

  function openViewer(showInfo = false) {
    menu = undefined;
    fullscreen = true;
    info = showInfo;
  }

  function openMenu(point: Point) {
    if (!busy && ready) menu = point;
  }

  function dismiss() {
    if (busy) return;
    if (!fullscreen) close();
    else if (menu) menu = undefined;
    else if (info) info = false;
    else close();
  }

  function openLink() {
    if (item.link) provider.openLink(item.link);
    if (menu) dismiss();
  }

  async function output(kind: 'save' | 'download' | 'copy') {
    if (!picture || !ready || busy) return;
    const { signal } = job;
    busy = true;
    feedback = '';
    fallback = false;
    clearTimeout(feedbackTimer);
    if (fullscreen) menu = undefined;
    try {
      let result = '';
      if (kind === 'copy') {
        await picture.copy();
        result = t('imageCopied');
      } else if (kind === 'download') {
        picture.download?.();
        result = t('imageRequested');
      } else {
        const status = await picture.save();
        if (status === 'saved') result = t('imageSaved');
        if (status === 'requested') result = t('imageRequested');
      }
      if (signal.aborted) return;
      feedback = result;
      if (!fullscreen && !result) return close();
      feedbackTimer = setTimeout(() => {
        feedback = '';
        if (!fullscreen) close();
      }, 2200);
    } catch (error) {
      if (signal.aborted) return;
      const code = error instanceof Error ? error.message : error;
      if (code === 'ATTACHMENT_UNAVAILABLE') {
        imageFailed(picture);
      } else {
        feedback =
          code === 'ATTACHMENT_ALREADY_EXISTS'
            ? t('errorFileExists')
            : code === 'ATTACHMENT_BUSY'
              ? t('imageOperationBusy')
              : kind === 'copy'
                ? t('imageClipboardDenied')
                : t('imageWriteFailed');
        fallback = kind === 'copy' || (kind === 'save' && !!picture.download);
      }
    } finally {
      busy = false;
    }
  }

  function keys(event: KeyboardEvent) {
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
      event.preventDefault();
      openMenu({ x: window.innerWidth / 2, y: window.innerHeight / 2 });
      return;
    }
    if (
      (event.ctrlKey || event.metaKey) &&
      event.key.toLowerCase() === 'c' &&
      !window.getSelection()?.toString()
    ) {
      event.preventDefault();
      if (!event.repeat) void output('copy');
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const k = event.key;
    if (k === 'PageUp' || k === 'PageDown') navigate(k === 'PageUp' ? -1 : 1);
    else if ((k === 'ArrowLeft' || k === 'ArrowRight') && (!view || view.fit))
      navigate(k === 'ArrowLeft' ? -1 : 1);
    else if (k.startsWith('Arrow') && frame && view) {
      const dx = k === 'ArrowLeft' ? 48 : k === 'ArrowRight' ? -48 : 0;
      const dy = k === 'ArrowUp' ? 48 : k === 'ArrowDown' ? -48 : 0;
      view = constrain(frame, { ...view, x: view.x + dx, y: view.y + dy });
    } else if (k === '1' || k === '0') reset(k === '1');
    else if (['+', '=', '-'].includes(k)) adjust(k === '-' ? -1 : 1);
    else return;
    event.preventDefault();
  }

  function canvas(node: HTMLElement) {
    return imageGestures(node, {
      current: () => (frame && view && decoded ? { frame, view } : undefined),
      move: (next) => (view = next),
      navigate,
      menu: openMenu,
      close: dismiss,
      toggle: () => (hidden = !hidden),
    });
  }

  // A disabled navigation control must not send the next keystroke to the editor.
  let dialog: HTMLDialogElement;
  async function keepFocus() {
    await tick();
    if (dialog?.open && !menu && !info && !dialog.contains(document.activeElement))
      dialog.focus({ preventScroll: true });
  }
  $: if (fullscreen && (busy || !ready || index >= 0) && !menu && !info) void keepFocus();

  onMount(() => {
    void load(initial);
  });
  onDestroy(release);
</script>

{#if fullscreen}
  <dialog
    use:imageDialog={{ dismiss, keys }}
    aria-label={t('viewImage')}
    class="viewer"
    class:quietMode={hidden}
    bind:this={dialog}
  >
    <div class="top tools">
      <strong dir="auto">{item.alt || t('imageLabel')}</strong>
      {#if multi}<span class="count wide">{position}</span>{/if}
      {#if item.link}<button
          title={t('imageOpenLink')}
          aria-label={t('imageOpenLink')}
          on:click={openLink}><Icon name="globe" /></button
        >{/if}
      <div class="space"></div>
      <button
        disabled={!ready || busy}
        title={t('imageCopy')}
        aria-label={t('imageCopy')}
        on:click={() => output('copy')}
        ><Icon name="copy" /><span class="wide">{t('imageCopy')}</span></button
      >
      <button
        disabled={!ready || busy}
        title={saveLabel}
        aria-label={saveLabel}
        on:click={() => output('save')}
        ><Icon name="download" /><span class="wide">{saveLabel}</span></button
      >
      <button
        disabled={!ready || busy}
        title={t('imageInfo')}
        aria-label={t('imageInfo')}
        on:click={() => (info = true)}><Icon name="info" /></button
      >
      <button
        class="exit"
        data-initial-focus
        disabled={busy}
        title={t('close')}
        aria-label={t('close')}
        on:click={dismiss}
        ><span class="wide"><Icon name="x" /></span><span class="narrow"
          ><Icon name="arrow-left" /></span
        ></button
      >
    </div>
    <div class="stage" bind:clientWidth={width} bind:clientHeight={height}>
      {#key index}
        <div class="canvas" use:canvas class:zoomed={view && !view.fit}>
          {#if picture && view}
            {#key picture}
              {@const current = picture}
              <img
                src={current.src}
                alt={item.alt || t('imageLabel')}
                draggable="false"
                referrerpolicy="no-referrer"
                style:width={current.width * view.scale + 'px'}
                style:height={current.height * view.scale + 'px'}
                style:transform={`translate(-50%, -50%) translate(${view.x}px, ${view.y}px)`}
                class:checker={current.mime === 'image/png'}
                class:waiting={!decoded}
                on:load={(e) => imageLoaded(e, current)}
                on:error={() => imageFailed(current)}
              />
            {/key}
          {/if}
          {#if failure}
            <div class="notice" role="status">
              <span>{t('attachmentUnavailable')}</span>
              <button on:click={() => load(index)}><Icon name="refresh-cw" />{t('retry')}</button>
            </div>
          {:else if !ready}
            <div class="notice" role="status">{t('imageLoading')}</div>
          {/if}
        </div>
      {/key}
      {#if feedback}
        <div class="notice feedback" role="status">
          {feedback}
          {#if fallback}
            <button on:click={() => output(picture?.download ? 'download' : 'save')}
              >{picture?.download ? t('imageDownload') : saveLabel}</button
            >
          {/if}
          <button title={t('close')} aria-label={t('close')} on:click={() => (feedback = '')}
            ><Icon name="x" size={16} /></button
          >
        </div>
      {/if}
    </div>
    {#if multi}
      <div class="nav tools">
        <button
          disabled={busy || index === 0}
          title={t('imagePrevious')}
          aria-label={t('imagePrevious')}
          on:click={() => navigate(-1)}><Icon name="arrow-left" /></button
        >
        <span class="count narrow">{position}</span>
        <button
          disabled={busy || index === sequence.length - 1}
          title={t('imageNext')}
          aria-label={t('imageNext')}
          on:click={() => navigate(1)}
          ><span class="reverse"><Icon name="arrow-left" /></span></button
        >
      </div>
    {/if}
    <div class="bottom tools">
      <button
        disabled={!ready || !frame || !view || nextScale(frame, view.scale, -1) === view.scale}
        title={t('imageZoomOut')}
        aria-label={t('imageZoomOut')}
        on:click={() => adjust(-1)}><span class="minus"></span></button
      >
      <span class="scale">{ready ? percent : '—'}</span>
      <button
        disabled={!ready || !frame || !view || nextScale(frame, view.scale, 1) === view.scale}
        title={t('imageZoomIn')}
        aria-label={t('imageZoomIn')}
        on:click={() => adjust(1)}><Icon name="plus" /></button
      >
      <span class="divider"></span>
      <button
        disabled={!ready}
        aria-pressed={view?.scale === 1 && !view.fit}
        aria-label={t('imageActual')}
        title={t('imageActual')}
        on:click={() => reset(true)}>1:1<span class="wide">{t('imageActual')}</span></button
      >
      <button
        disabled={!ready}
        aria-pressed={!!view?.fit}
        title={t('imageFit')}
        aria-label={t('imageFit')}
        on:click={() => reset(false)}
      >
        <svg
          width="20"
          height="20"
          viewBox="0 0 20 20"
          stroke="currentColor"
          stroke-width="1.7"
          stroke-linecap="round"
          stroke-linejoin="round"
          fill="none"
          aria-hidden="true"><path d="M3 7V3h4m6 0h4v4m0 6v4h-4M7 17H3v-4" /></svg
        >
        <span class="wide">{t('imageFit')}</span>
      </button>
    </div>
    <span class="sr" aria-live="polite"
      >{item.alt || t('imageLabel')} {multi ? position : ''} {announce}</span
    >
  </dialog>
{/if}

{#if menu}
  <dialog
    class="panel menu"
    use:imageDialog={{ dismiss, point: menu }}
    aria-label={t('imageActions')}
  >
    {#if !fullscreen}
      <button disabled={busy} on:click={() => openViewer()}
        ><Icon name="eye" />{t('viewImage')}</button
      >
    {/if}
    <button disabled={!ready || busy} on:click={() => output('copy')}
      ><Icon name="copy" />{t('imageCopy')}</button
    >
    <button disabled={!ready || busy} on:click={() => output('save')}
      ><Icon name="download" />{saveLabel}</button
    >
    <button disabled={!ready || busy} on:click={() => openViewer(true)}
      ><Icon name="info" />{t('imageInfo')}</button
    >
    {#if item.link}<button disabled={busy} on:click={openLink}
        ><Icon name="globe" />{t('imageOpenLink')}</button
      >{/if}
    {#if failure}<div role="status">{t('attachmentUnavailable')}</div>{/if}
    {#if feedback}
      <div role="status">{feedback}</div>
      {#if fallback && picture?.download}
        <button on:click={() => output('download')}
          ><Icon name="download" />{t('imageDownload')}</button
        >
      {/if}
    {/if}
  </dialog>
{:else if info && picture}
  <dialog class="panel details" use:imageDialog={{ dismiss }} aria-label={t('imageInfo')}>
    <div class="heading">
      <strong>{t('imageInfo')}</strong>
      <button title={t('close')} aria-label={t('close')} on:click={dismiss}
        ><Icon name="x" /></button
      >
    </div>
    <dl>
      <dt>{t('imageDimensions')}</dt>
      <dd>{t('imagePixels', { width: picture.width, height: picture.height })}</dd>
      <dt>{t('imageFormat')}</dt>
      <dd>{picture.mime === 'image/png' ? 'PNG' : 'JPEG'}</dd>
      <dt>{t('imageSize')}</dt>
      <dd>{sizeText(picture.size)}</dd>
    </dl>
  </dialog>
{/if}

<style>
  dialog {
    margin: 0;
    padding: 0;
    border: 0;
    color: var(--ink);
    background: var(--surface);
    font: inherit;
    overscroll-behavior: contain;
  }
  dialog::backdrop {
    background: transparent;
  }
  .viewer[open] {
    position: fixed;
    inset: 0;
    width: 100vw;
    height: 100%;
    height: 100dvh;
    max-width: none;
    max-height: none;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--canvas);
    outline: none;
    user-select: none;
    --control: 36px;
    --pad: 16px;
  }
  .tools,
  .notice,
  .heading {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: var(--control, 36px);
    min-height: var(--control, 36px);
    padding: 0 8px;
    border-radius: 7px;
    flex: none;
    white-space: nowrap;
  }
  button:hover:not(:disabled) {
    background: var(--hover);
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  button[aria-pressed='true'] {
    background: var(--selected);
    color: var(--accent);
  }
  button span {
    display: flex;
    align-items: center;
  }
  .top {
    padding: calc(8px + env(safe-area-inset-top)) var(--pad) 8px;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }
  .top strong {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-inline: 4px;
  }
  .space {
    flex: 1;
  }
  .count,
  .scale {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    min-width: 4em;
    text-align: center;
  }
  .count {
    color: var(--muted);
  }
  .stage {
    position: relative;
    flex: 1;
    min-height: 0;
    margin: var(--pad) 64px;
  }
  .canvas {
    position: absolute;
    inset: 0;
    overflow: hidden;
    touch-action: none;
    display: grid;
    place-items: center;
  }
  .canvas img {
    position: absolute;
    top: 50%;
    left: 50%;
    max-width: none;
    max-height: none;
    cursor: zoom-in;
    border-radius: 2px;
  }
  .zoomed img {
    cursor: grab;
  }
  .zoomed img:active {
    cursor: grabbing;
  }
  .waiting {
    visibility: hidden;
  }
  .checker {
    background: repeating-conic-gradient(var(--hover) 0 25%, var(--surface) 0 50%) 50% / 16px 16px;
  }
  .notice {
    justify-content: center;
    flex-wrap: wrap;
    color: var(--muted);
  }
  .feedback {
    position: absolute;
    left: 50%;
    bottom: 8px;
    transform: translateX(-50%);
    width: max-content;
    max-width: 100%;
    color: var(--ink);
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
    box-shadow: 0 6px 14px var(--shadow);
    padding: 4px 6px 4px 12px;
  }
  .feedback button,
  .menu div {
    color: var(--accent);
  }
  .nav {
    position: absolute;
    top: 50%;
    inset-inline: 12px;
    justify-content: space-between;
    pointer-events: none;
  }
  .nav button {
    pointer-events: auto;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 50%;
  }
  .reverse {
    transform: rotate(180deg);
  }
  .bottom {
    justify-content: center;
    padding: 7px 4px calc(7px + env(safe-area-inset-bottom));
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
  .divider {
    height: 18px;
    width: 1px;
    background: var(--border);
    margin: 0 8px;
  }
  .minus {
    height: 2px;
    width: 14px;
    border-radius: 1px;
    background: currentColor;
  }
  .panel {
    position: fixed;
    inset: auto;
    border: 1px solid var(--border);
    border-radius: 12px;
    box-shadow: 0 8px 28px var(--shadow);
    max-width: calc(100vw - 12px);
    max-height: calc(100dvh - 12px);
  }
  .menu {
    padding: 5px;
    width: max-content;
  }
  .menu button {
    display: flex;
    width: 100%;
    justify-content: flex-start;
    padding-inline: 12px;
    gap: 12px;
  }
  .menu div {
    border-top: 1px solid var(--border);
    margin-top: 4px;
    padding: 8px 12px;
    max-width: 17rem;
  }
  .details {
    right: 16px;
    top: 62px;
    padding: 10px 16px 16px;
    min-width: min(19rem, 92vw);
    max-height: calc(100dvh - 78px);
  }
  .heading {
    justify-content: space-between;
    margin-bottom: 6px;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    margin: 0;
    gap: 12px 20px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    text-align: right;
    margin: 0;
  }
  .narrow {
    display: none;
  }
  .quietMode .tools {
    opacity: 0;
    pointer-events: none;
  }
  .quietMode button {
    pointer-events: none;
  }
  .quietMode .tools:has(:focus-visible) {
    opacity: 1;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  @media (max-width: 700px), (pointer: coarse) {
    .viewer[open],
    .panel {
      --control: 48px;
      --pad: 6px;
    }
    .top,
    .bottom {
      gap: 2px;
      padding-block-start: calc(3px + env(safe-area-inset-top));
      padding-block-end: 3px;
    }
    .bottom {
      padding-block: 3px calc(3px + env(safe-area-inset-bottom));
    }
    .top strong {
      font-size: 1rem;
    }
    .exit {
      order: -1;
    }
    .wide {
      display: none;
    }
    .narrow {
      display: inline-flex;
      justify-content: center;
    }
    .stage {
      margin: var(--pad);
    }
    .nav {
      position: static;
      justify-content: center;
      gap: 12px;
    }
    .nav button {
      background: none;
      border: 0;
    }
    .divider {
      margin: 0 5px;
    }
    .details {
      right: 0;
      left: 0;
      top: auto;
      bottom: 0;
      max-width: none;
      max-height: 96dvh;
      border-radius: 14px 14px 0 0;
      padding-bottom: calc(18px + env(safe-area-inset-bottom));
    }
  }
</style>
