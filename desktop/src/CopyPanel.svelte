<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { Language } from './lib/i18n';
  import { makeCopy, textFromNote, type PrepareCopy, type CopyFormat } from './lib/note-copy';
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
  let busy = false;
  let message = '';
  let failed = false;
  let running: AbortController | undefined;
  let panel: HTMLElement;
  let pending:
    { save: () => Promise<boolean>; dispose: () => Promise<unknown>; count: number } | undefined;
  function reset() {
    running?.abort();
    running = undefined;
    void pending?.dispose();
    pending = undefined;
    message = '';
    failed = false;
  }
  onDestroy(reset);
  async function start(clipboard = false) {
    if (busy) return;
    busy = true;
    failed = false;
    message = '';
    const signal = (running ??= new AbortController()).signal;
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
        await navigator.clipboard.writeText(textFromNote(source, opt.image));
        message = w('已复制正文', 'Text copied');
        return;
      }
      if (!pending) {
        const context = await prepare(format, signal);
        try {
          const out = await makeCopy(source, format, opt, context, signal);
          signal.throwIfAborted();
          pending = {
            count: out.count,
            dispose: context.dispose,
            save: () => context.save(out.blob, out.extension),
          };
          if (out.count > 1) return;
        } catch (error) {
          await context.dispose();
          throw error;
        }
      }
      const task = pending;
      const saved = await task.save();
      pending = undefined;
      await task.dispose();
      if (saved) message = w('已交给系统保存', 'Sent to the system for saving');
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
      if (pending?.count === 1 || message || failed || signal.aborted) {
        await pending?.dispose();
        pending = undefined;
      }
      busy = false;
    }
  }
</script>

<section class="copy-panel" bind:this={panel} aria-busy={busy}>
  <p>
    {w(
      '仅包含此刻的内容。撤销公开链接无法收回已发出的副本。',
      'A snapshot of this note. Stopping a link cannot recall a copy.',
    )}
  </p>
  <div class="choices">
    {#each kinds as k (k)}
      <button
        disabled={busy}
        aria-pressed={format === k}
        on:click={() => {
          reset();
          format = k;
        }}>{k === 'md' ? 'Markdown' : k.toUpperCase()}</button
      >
    {/each}
  </div>
  {#if format === 'md' && hasImages}<small
      >{w(
        '仅原文，含内部图片引用。需要图片请选择 ZIP。',
        'Source only, with internal references. Choose ZIP for images.',
      )}</small
    >
  {:else if format === 'zip'}<small>{w('Markdown 与图片附件', 'Markdown with images')}</small>
  {:else if format === 'png'}
    <div class="choices">
      <select
        disabled={busy}
        bind:value={scheme}
        on:change={reset}
        aria-label={w('图片主题', 'Image theme')}
      >
        <option value="auto">{w('跟随外观', 'Current theme')}</option><option value="light"
          >{w('浅色', 'Light')}</option
        ><option value="dark">{w('深色', 'Dark')}</option></select
      >
      <label
        ><input disabled={busy} type="checkbox" bind:checked={dated} on:change={reset} />{w(
          '日期',
          'Date',
        )}</label
      >
      <label
        ><input disabled={busy} type="checkbox" bind:checked={brand} on:change={reset} />DJHX MEMO</label
      >
    </div>
  {/if}
  {#if pending && pending.count > 1}<p>
      {pending.count}{w(' 张分段图片，将保存为 ZIP', ' images will be saved as a ZIP file')}
    </p>{/if}
  {#if message}<small class:error={failed} role="status">{message}</small>{/if}
  <div class="choices actions">
    {#if format === 'txt'}<button disabled={busy} on:click={() => start(true)}
        >{w('复制文字', 'Copy text')}</button
      >{/if}
    {#if busy}<button on:click={reset}>{w('取消', 'Cancel')}</button>{/if}
    <button class="primary-button" disabled={busy} on:click={() => start()}
      >{busy ? w('处理中…', 'Working…') : w('保存副本', 'Save copy')}</button
    >
  </div>
</section>

<style>
  .copy-panel {
    display: grid;
    gap: 1rem;
    min-width: 0;
  }
  .choices {
    display: flex;
    gap: 0.35rem;
    flex-wrap: wrap;
    align-items: center;
  }
  p,
  small {
    margin: 0;
    color: var(--muted);
    line-height: 1.55;
  }
  .error {
    color: var(--danger);
  }
  button[aria-pressed='true'] {
    background: var(--accent);
    color: var(--on-accent, #fff);
  }
  label {
    display: flex;
    gap: 0.35rem;
    align-items: center;
  }
  label input {
    width: auto;
  }
  .actions {
    justify-content: flex-end;
  }
</style>
