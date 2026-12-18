<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { createTranslator, type Language } from './lib/i18n';
  import { previewMatches } from './lib/preview-selection';

  export let language: Language;
  export let pane: HTMLElement | undefined;
  export let source: string;
  export let copySource: () => void;

  let input: HTMLInputElement;
  let term = '';
  let visible = false;
  let composing = false;
  let position = 0;
  let matches: ReturnType<typeof previewMatches> | undefined;
  let observer: MutationObserver | undefined;
  let frame = 0;
  let active = true;
  const all = 'memo-read-only-hits';
  const current = 'memo-read-only-current';
  $: t = createTranslator(language);
  $: total = matches?.count ?? 0;
  $: sourceOnly = total === 0 && !!term && source.toLowerCase().includes(term.toLowerCase());

  function clearHighlight() {
    CSS.highlights?.delete(all);
    CSS.highlights?.delete(current);
  }

  function reveal() {
    const range = matches?.range(position);
    if (!range || !pane) return;
    if (CSS.highlights) {
      const hit = new Highlight(range);
      hit.priority = 1;
      CSS.highlights.set(current, hit);
    } else {
      // Older WebViews lack CSS Highlights. Select only this rendered hit.
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
    }
    const bounds = range.getBoundingClientRect();
    const view = pane.getBoundingClientRect();
    if (bounds.top < view.top || bounds.bottom > view.bottom)
      pane.scrollTop += bounds.top - view.top - view.height / 3;
  }

  function refresh(reset: boolean) {
    if (composing) return;
    clearHighlight();
    const article = pane?.querySelector('article');
    matches = article && term ? previewMatches(article, term) : undefined;
    if (reset || !matches || position >= matches.count) position = 0;
    if (!matches) return;
    if (CSS.highlights) {
      const hits = new Highlight();
      for (let index = 0; index < Math.min(matches.count, 500); index++) {
        const range = matches.range(index);
        if (range) hits.add(range);
      }
      CSS.highlights.set(all, hits);
    }
    reveal();
  }

  function step(backward: boolean) {
    if (!total || composing) return;
    position = (position + (backward ? -1 : 1) + total) % total;
    reveal();
  }

  export async function open(query?: string) {
    visible = true;
    if (query !== undefined) term = query;
    await tick();
    if (!active || !visible || !pane) return;
    input.focus();
    input.select();
    observer?.disconnect();
    observer = new MutationObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => refresh(false));
    });
    observer.observe(pane, { childList: true, subtree: true, characterData: true });
    refresh(true);
  }

  function dismiss() {
    observer?.disconnect();
    cancelAnimationFrame(frame);
    clearHighlight();
    matches = undefined;
    visible = false;
  }

  function close() {
    dismiss();
    pane?.focus({ preventScroll: true });
  }

  function key(event: KeyboardEvent) {
    if (
      !visible ||
      event.defaultPrevented ||
      event.isComposing ||
      event.keyCode === 229 ||
      composing ||
      document.querySelector('dialog[open],[aria-modal=true]')
    )
      return;
    const target = event.target;
    if (
      target !== input &&
      target !== document.body &&
      !(target instanceof Node && pane?.contains(target))
    )
      return;
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
    } else if (
      event.key === 'F3' ||
      (event.key === 'Enter' && target === input) ||
      ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'g')
    ) {
      event.preventDefault();
      step(event.shiftKey);
    }
  }

  onDestroy(() => {
    active = false;
    dismiss();
  });
</script>

<svelte:document on:keydown={key} />

{#if visible}
  <div class="preview-find" role="search" aria-label={t('searchCurrent')}>
    <input
      bind:this={input}
      type="text"
      maxlength="4096"
      value={term}
      aria-label={t('findPlaceholder')}
      placeholder={t('findPlaceholder')}
      on:input={(event) => {
        term = event.currentTarget.value;
        refresh(true);
      }}
      on:compositionstart={() => (composing = true)}
      on:compositionend={() => {
        composing = false;
        refresh(true);
      }}
    />
    <div class="feedback" role="status">
      {#if sourceOnly}
        <span>{t('markdownOnlyMatch')}</span>
        <button type="button" on:click={copySource}>{t('copyMarkdownSource')}</button>
      {:else if term}
        {total ? t('findCount', { current: position + 1, total }) : t('searchNoResults')}
      {/if}
    </div>
    <button
      type="button"
      aria-label={t('findPrev')}
      title={t('findPrev')}
      disabled={!total}
      on:click={() => step(true)}
      ><span class="up"><Icon name="chevron-down" size={16} /></span></button
    >
    <button
      type="button"
      aria-label={t('findNext')}
      title={t('findNext')}
      disabled={!total}
      on:click={() => step(false)}><Icon name="chevron-down" size={16} /></button
    >
    <button type="button" aria-label={t('findClose')} title={t('findClose')} on:click={close}
      ><Icon name="x" size={16} /></button
    >
  </div>
{/if}

<style>
  .preview-find {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    flex-shrink: 0;
    gap: 0.35rem;
    padding: 0.4rem 0.8rem;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
    color: var(--muted);
    font-size: 0.86rem;
  }
  input {
    min-width: 0;
    flex: 1 1 8rem;
    padding: 0.35rem 0.6rem;
    color: inherit;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--canvas);
  }
  button,
  .feedback {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }
  .feedback {
    flex-wrap: wrap;
  }
  button {
    min-height: 2rem;
    padding: 0.35rem;
    color: inherit;
    border-radius: 6px;
  }
  button:hover {
    background: var(--hover);
  }
  .up {
    display: flex;
    transform: rotate(180deg);
  }
  :global(::highlight(memo-read-only-hits)) {
    background-color: color-mix(in srgb, var(--accent) 28%, transparent);
  }
  :global(::highlight(memo-read-only-current)) {
    background-color: #fed581;
    color: #192923;
  }
</style>
