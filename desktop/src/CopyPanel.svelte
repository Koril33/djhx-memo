<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { Language } from './lib/i18n';
  import {
    estimatedPages,
    makeCopy,
    textFromNote,
    type PrepareCopy,
    type CopyFormat,
  } from './lib/note-copy';
  export let language: Language;
  export let source: string;
  export let prepare: PrepareCopy;
  const w = (zh: string, en: string) => (language === 'zh-CN' ? zh : en);
  const hasImages = source.includes('![');
  const kinds: CopyFormat[] = hasImages
    ? ['txt', 'md', 'zip', 'png', 'pdf']
    : ['txt', 'md', 'png', 'pdf'];
  let format: CopyFormat = 'txt';
  let scheme = 'auto';
  let dated = false;
  let brand = false;
  $: pages = format === 'png' ? estimatedPages(source, dated || brand) : undefined;
  let busy = false;
  let message = '';
  let failed = false;
  let running: AbortController | undefined;
  let panel: HTMLElement;
  function reset() {
    running?.abort();
    message = '';
    failed = false;
  }
  onDestroy(reset);

  async function start(clipboard = false) {
    if (busy) return;
    busy = true;
    failed = false;
    message = '';
    const signal = (running = new AbortController()).signal;
    const text = source;
    const kind = format;
    const opt = {
      image: w('图片', 'Image'),
      dark:
        scheme === 'dark' ||
        (scheme === 'auto' && getComputedStyle(panel).colorScheme.includes('dark')),
      brand,
      dated,
    };
    try {
      if (clipboard) {
        await navigator.clipboard.writeText(textFromNote(text, opt.image));
        if (!signal.aborted) message = w('已复制正文', 'Text copied');
        return;
      }
      const context = await prepare(kind, signal);
      try {
        signal.throwIfAborted();
        const out = await makeCopy(text, kind, opt, context, signal);
        signal.throwIfAborted();
        // All pages belong to this request. The target picker still runs once.
        const saved = await context.save(out.blob, out.extension);
        if (saved && !signal.aborted) {
          const pages =
            out.count > 1 ? w(`（${out.count} 张图片，ZIP）`, ` (${out.count} images, ZIP)`) : '';
          message = w('已交给系统保存', 'Sent to the system for saving') + pages;
        }
      } finally {
        await context.dispose();
      }
    } catch {
      if (!signal.aborted) {
        failed = true;
        message = clipboard
          ? w('无法访问剪贴板', 'Clipboard unavailable')
          : w(
              '无法生成副本。请检查图片、权限和可用空间，或选择 TXT。',
              'Could not create the copy. Check images, permissions and storage, or choose TXT.',
            );
      }
    } finally {
      running = undefined;
      busy = false;
    }
  }
</script>

<section class="copy-panel" bind:this={panel} aria-busy={busy}>
  <div class="field">
    <span>{w('文件格式', 'File format')}</span>
    <div class="seg" role="group" aria-label={w('文件格式', 'File format')}>
      {#each kinds as k (k)}
        <button
          type="button"
          disabled={busy}
          aria-pressed={format === k}
          on:click={() => {
            reset();
            format = k;
          }}>{k === 'md' ? 'Markdown' : k.toUpperCase()}</button
        >
      {/each}
    </div>
  </div>
  {#if format === 'png'}
    <div class="field">
      <span>{w('图片外观', 'Image theme')}</span>
      <div class="seg" role="group" aria-label={w('图片外观', 'Image theme')}>
        {#each ['auto', 'light', 'dark'] as option (option)}
          <button
            type="button"
            disabled={busy}
            aria-pressed={scheme === option}
            on:click={() => {
              reset();
              scheme = option;
            }}
          >
            {option === 'auto'
              ? w('跟随应用', 'App theme')
              : option === 'light'
                ? w('浅色', 'Light')
                : w('深色', 'Dark')}
          </button>
        {/each}
      </div>
    </div>
    <div class="options">
      <label
        ><input disabled={busy} type="checkbox" bind:checked={dated} on:change={reset} />{w(
          '显示日期',
          'Show date',
        )}</label
      >
      <label
        ><input disabled={busy} type="checkbox" bind:checked={brand} on:change={reset} />{w(
          '显示品牌',
          'Show brand',
        )}</label
      >
    </div>
    <small
      >{#if pages}<span>{w(`预计 ${pages} 张。`, `Estimated images: ${pages}. `)}</span>{/if}{w(
        '长文会分成多张图片，保存时自动打包为 ZIP。',
        'Long notes are saved as a ZIP of numbered images.',
      )}</small
    >
  {:else if format === 'md' && hasImages}
    <small
      >{w(
        '保留原文中的图片引用。要包含附件，请选择 ZIP。',
        'Keeps image references only. Choose ZIP to include the attachments.',
      )}</small
    >
  {:else if format === 'zip'}
    <small>{w('Markdown 原文和图片附件', 'Markdown source with image attachments')}</small>
  {:else if format === 'txt'}
    <small
      >{w(
        '仅保留可读文字，图片将以文字代替。',
        'Readable text with labels in place of images.',
      )}</small
    >
  {/if}
  <small class="hint"
    >{w(
      '副本仅包含此刻的内容，发出后无法撤回。',
      'A copy contains this version only and cannot be recalled.',
    )}</small
  >
  {#if message}<small class:error={failed} role="status">{message}</small>{/if}
  <div class="actions">
    {#if format === 'txt'}<button
        class="secondary-button"
        disabled={busy}
        on:click={() => start(true)}>{w('复制文字', 'Copy text')}</button
      >{/if}
    {#if busy}<button on:click={reset}>{w('取消', 'Cancel')}</button>{/if}
    <button class="primary-button" disabled={busy} on:click={() => start()}
      >{busy ? w('处理中…', 'Working…') : w('保存副本', 'Save copy')}</button
    >
  </div>
</section>

<style>
  .copy-panel,
  .field {
    display: grid;
    gap: 0.9rem;
    min-width: 0;
  }
  .field {
    gap: 0.45rem;
    font-size: 0.94rem;
    font-weight: 550;
  }
  .options,
  .actions,
  .seg {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.85rem;
    min-width: 0;
  }
  .seg {
    gap: 3px;
    align-items: stretch;
    padding: 3px;
    border-radius: 10px;
    background: var(--hover);
  }
  .seg button {
    flex: 1 0 auto;
    min-height: 34px;
    padding: 5px 8px;
    font-weight: 400;
    font-size: 0.92rem;
    color: var(--muted);
    border-radius: 7px;
  }
  .seg button[aria-pressed='true'] {
    background: var(--surface);
    box-shadow: 0 1px 3px var(--shadow);
    font-weight: 650;
    color: var(--accent);
  }
  small {
    color: var(--muted);
    font-size: 0.9rem;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--danger);
  }
  label {
    display: flex;
    gap: 0.4rem;
    align-items: center;
    min-height: 30px;
  }
  label input {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }
  .actions {
    justify-content: flex-end;
    padding-top: 1rem;
    border-top: 1px solid var(--border);
  }
  .actions .secondary-button {
    padding: 7px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  @media (pointer: coarse) {
    .seg button,
    label,
    .actions button {
      min-height: 44px;
    }
  }
</style>
