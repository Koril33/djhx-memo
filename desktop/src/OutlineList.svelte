<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { EditorView } from '@codemirror/view';
  import type { Heading } from './lib/headings';
  import type { Language } from './lib/i18n';
  import { activeOutlineIndex, outlineRows } from './lib/outline-tree';
  import Icon from './Icon.svelte';

  export let headings: Heading[];
  export let jump: (heading: Heading) => void;
  export let language: Language;
  export let view: EditorView | undefined;
  export let preview: HTMLElement | undefined;
  export let disabled: boolean;
  export let web = false;

  // Offsets move on almost every edit. Rebuild the visible tree only when
  // its labels/depths actually change, and always jump using current offsets.
  let structure: Heading[] = [];
  let collapsed = new Set<number>();
  let active = -1;
  let stop = () => {};
  let frame = 0;
  let manual: number | undefined;
  $: if (
    structure.length !== headings.length ||
    headings.some((h, i) => h.label !== structure[i].label || h.level !== structure[i].level)
  ) {
    structure = headings;
    collapsed = new Set();
  }
  $: rows = outlineRows(structure, collapsed);
  function toggle(index: number) {
    if (disabled) return;
    if (collapsed.has(index)) collapsed.delete(index);
    else collapsed.add(index);
    collapsed = new Set(collapsed);
  }
  function open(index: number) {
    if (disabled || !headings[index]) return;
    manual = index;
    active = index;
    jump(headings[index]);
  }
  function current(scroll: boolean) {
    if (disabled || !headings.length) return;
    let offset: number;
    if (view) {
      offset = scroll
        ? view.lineBlockAtHeight(
            Math.max(0, view.scrollDOM.getBoundingClientRect().top - view.documentTop),
          ).from
        : view.state.selection.main.head;
    } else if (preview) {
      const children = preview.querySelector('article')?.children;
      if (!children?.length) return;
      const top = preview.getBoundingClientRect().top;
      let lo = 0,
        hi = children.length - 1;
      while (lo < hi) {
        const mid = (lo + hi) >>> 1;
        if (children[mid].getBoundingClientRect().bottom <= top) lo = mid + 1;
        else hi = mid;
      }
      offset = Number(children[lo].getAttribute('data-source-from') ?? 0);
    } else return;
    active = activeOutlineIndex(headings, offset);
  }
  function listen(source: EditorView | undefined, pane: HTMLElement | undefined) {
    stop();
    const target = source?.scrollDOM ?? pane;
    if (!target) return;
    const abort = new AbortController();
    const opts = { signal: abort.signal, passive: true };
    const schedule = (scroll: boolean) => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        if (manual === undefined) current(scroll);
      });
    };
    const release = () => {
      manual = undefined;
    };
    for (const type of ['wheel', 'touchstart', 'pointerdown', 'keydown', 'beforeinput'])
      target.addEventListener(type, release, opts);
    target.addEventListener('scroll', () => schedule(true), opts);
    if (source)
      for (const type of ['keyup', 'pointerup'])
        target.addEventListener(type, () => schedule(false), opts);
    schedule(true);
    stop = () => {
      abort.abort();
      cancelAnimationFrame(frame);
    };
  }
  $: listen(view, preview);
  $: if (!disabled && headings && manual === undefined) current(false);
  onDestroy(() => stop());
</script>

<!-- Invalidate one interaction boundary while projections catch up.
     Updating every button on every keystroke stalls large outlines. -->
<div class="tree" inert={disabled} aria-busy={disabled}>
  {#each rows as row (row.index)}
    <div class="entry" class:root={row.depth === 0} style:--indent={row.depth}>
      {#if row.parent}
        <button
          class="fold"
          type="button"
          aria-expanded={!collapsed.has(row.index)}
          aria-label={(language === 'zh-CN'
            ? collapsed.has(row.index)
              ? '展开'
              : '折叠'
            : collapsed.has(row.index)
              ? 'Expand'
              : 'Collapse') +
            ' ' +
            row.label}
          on:click={() => toggle(row.index)}><Icon name="chevron-down" size={14} /></button
        >
      {/if}
      <button
        type="button"
        class="label"
        class:outline-item={!web}
        class:outline-heading={web}
        aria-current={active === row.index ? 'location' : undefined}
        title={row.label}
        on:click={() => open(row.index)}>{row.label}</button
      >
    </div>
  {/each}
</div>

<style>
  .tree {
    min-width: 0;
  }
  .entry {
    display: flex;
    align-items: center;
    min-width: 0;
    padding-inline-start: calc(var(--indent) * 0.85rem);
  }
  .label {
    flex: 1;
    display: block;
    min-height: 2.35rem;
    min-width: 0;
    color: var(--ink);
    text-align: start;
    padding: 0.4rem 0.5rem;
    border-radius: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 400;
    font-size: 0.93rem;
    line-height: 1.5;
  }
  .root .label {
    font-weight: 550;
  }
  .fold {
    width: 1.6rem;
    flex-shrink: 0;
    display: inline-grid;
    place-items: center;
    min-height: 2.35rem;
    padding: 0;
    color: var(--muted);
  }
  .fold[aria-expanded='false'] :global(svg) {
    transform: rotate(-90deg);
  }
  .label:only-child {
    margin-inline-start: 1.6rem;
  }
  .label[aria-current='location'] {
    background: var(--selected);
    color: var(--accent);
    font-weight: 650;
    box-shadow: inset 3px 0 var(--accent);
  }
  .label:hover,
  .fold:hover {
    color: var(--accent);
  }
  @media (pointer: coarse) {
    .label,
    .fold {
      min-height: 44px;
    }
    .fold {
      width: 2.3rem;
    }
    .label:only-child {
      margin-inline-start: 2.3rem;
    }
  }
</style>
