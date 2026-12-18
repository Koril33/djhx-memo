<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { createTranslator, type Language } from './lib/i18n';
  import { formatTime, type Preferences } from './lib/preferences';
  import type { ShareState } from './lib/types';

  export let row: ShareState;
  export let language: Language;
  export let timeZone: Preferences['timeZone'];
  export let paused: boolean;
  export let busy: boolean;
  export let unknown = false;
  export let canPublish = true;
  export let single = true;
  export let imageHelp = false;
  export let onWrite: (op: 'create' | 'rotate' | 'revoke', seconds: number) => void;
  export let onReview: (() => void) | undefined = undefined;

  $: t = createTranslator(language);
  $: zone = timeZone === 'system' ? Intl.DateTimeFormat().resolvedOptions().timeZone : timeZone;
  let days = 7;
  let confirm: 'rotate' | 'revoke' | null = null;
  let cancelButton: HTMLButtonElement;
  let origin: HTMLElement | null = null;
  let copied: boolean | null = null;
  $: locked = busy || unknown;

  async function review(op: 'rotate' | 'revoke', event: MouseEvent) {
    if (locked) return;
    if (op === 'rotate' && onReview) return onReview();
    copied = null;
    days = 7;
    origin = (event.currentTarget as HTMLElement).closest('li');
    confirm = op;
    await tick();
    cancelButton?.focus();
  }
  function back() {
    const previous = confirm;
    confirm = null;
    void tick().then(() =>
      origin?.querySelector<HTMLElement>(`[data-share-edit="${previous}"]`)?.focus(),
    );
  }
  function escape(event: KeyboardEvent) {
    if (confirm && event.key === 'Escape' && !event.isComposing) {
      event.preventDefault();
      event.stopImmediatePropagation();
      back();
    }
  }
  function submit(op: 'rotate' | 'revoke' | 'create') {
    if (locked || (op !== 'revoke' && (!canPublish || paused))) return;
    confirm = null;
    copied = null;
    onWrite(op, days * 86400);
    days = 7;
  }
  async function copy() {
    if (!row.share || locked || paused) return;
    const url = row.share.url;
    try {
      await navigator.clipboard.writeText(url);
      if (row.share?.url === url && !locked) copied = true;
    } catch {
      copied = false;
    }
  }
</script>

<svelte:window on:keydown|capture={escape} />

<div class="link-panel">
  {#if row.share && !confirm}
    {#if !unknown}
      <div class="summary">
        {#if !paused}<strong>{t('shareActive')}</strong>{/if}
        <small
          >{t('shareUntil', { time: formatTime(row.share.expires_at, language, timeZone, '—') })} · {zone}</small
        >
      </div>
      <input
        type="text"
        readonly
        value={row.share.url}
        aria-label={t('sharePublic')}
        on:focus={(e) => e.currentTarget.select()}
      />
      {#if !paused && single}
        <p>{t('shareVisibility')}</p>
        {#if imageHelp}
          <details>
            <summary>{t('shareImageHelp')}</summary>
            <p>{t('shareOldLink')}</p>
          </details>
        {/if}
      {/if}
    {/if}
    <div class="manage">
      {#if !paused && (single || onReview)}
        <button
          type="button"
          data-share-edit="rotate"
          class="secondary"
          disabled={locked || !canPublish}
          on:click={(e) => review('rotate', e)}>{t('shareRotate')}</button
        >
      {/if}
      <button
        type="button"
        data-share-edit="revoke"
        class="stop"
        disabled={locked}
        on:click={(e) => review('revoke', e)}>{t('shareRevoke')}</button
      >
    </div>
    {#if !paused}
      <div class="actions">
        {#if copied !== null && !unknown}
          <p role="status">{t(copied ? 'shareCopied' : 'shareCopyFailure')}</p>
        {/if}
        <button type="button" class="primary-button" disabled={locked} on:click={copy}>
          <Icon name="copy" size={16} />{t('shareCopy')}
        </button>
      </div>
    {/if}
  {:else if confirm === 'revoke'}
    <p class="warning">{t('stopShareConfirm')}</p>
    <div class="actions">
      <button type="button" bind:this={cancelButton} class="secondary" on:click={back}
        >{t('cancel')}</button
      >
      <button
        type="button"
        data-testid="confirm-revoke"
        class="danger-button"
        disabled={locked}
        on:click={() => submit('revoke')}>{t('shareRevoke')}</button
      >
    </div>
  {:else if !paused}
    {#if confirm === 'rotate'}<p class="warning">{t('shareResetConfirm')}</p>{/if}
    <p>{t('shareConfirm')}</p>
    <fieldset disabled={locked || !canPublish}>
      <legend>{t('shareExpires')}</legend>
      <div class="durations">
        {#each [1, 7, 30] as d (d)}
          <button type="button" aria-pressed={days === d} on:click={() => (days = d)}
            >{t('shareDays', { days: d })}</button
          >
        {/each}
      </div>
    </fieldset>
    <div class="actions">
      {#if confirm === 'rotate'}
        <button type="button" bind:this={cancelButton} class="secondary" on:click={back}
          >{t('cancel')}</button
        >
        <button
          type="button"
          data-testid="confirm-rotate"
          class="primary-button"
          disabled={locked || !canPublish}
          on:click={() => submit('rotate')}>{t('shareRotate')}</button
        >
      {:else}
        <button
          type="button"
          data-testid="create-share"
          class="primary-button"
          disabled={locked || !canPublish}
          on:click={() => submit('create')}>{t('shareCreate')}</button
        >
      {/if}
    </div>
  {:else}
    <p>{t('shareEmpty')}</p>
  {/if}
  {#if unknown && !busy}<p role="status">{t('shareUnconfirmed')}</p>{/if}
</div>

<style>
  .link-panel {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 1rem;
    min-width: 0;
    width: 100%;
  }
  .summary,
  .actions,
  .manage {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.65rem;
  }
  .summary,
  .manage {
    justify-content: space-between;
  }
  .summary strong {
    color: var(--accent);
    font-size: 0.9rem;
    font-weight: 600;
  }
  .actions {
    justify-content: flex-end;
    border-top: 1px solid var(--border);
    padding-top: 0.95rem;
    margin-top: 0.2rem;
  }
  .actions p {
    margin-inline-end: auto;
  }
  input {
    min-width: 0;
    width: 100%;
    box-sizing: border-box;
    padding: 0.7rem 0.8rem;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: inherit;
    background: var(--secondary);
    font:
      0.88rem/1.5 ui-monospace,
      monospace;
    user-select: text;
  }
  p,
  small,
  details {
    margin: 0;
    font-size: 0.875rem;
    text-align: start;
    line-height: 1.6;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
    color: var(--accent);
  }
  details p {
    margin-top: 0.45rem;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  legend {
    font-weight: 550;
    margin-bottom: 0.45rem;
    padding: 0;
  }
  .durations {
    display: flex;
    gap: 0.2rem;
    background: var(--secondary);
    padding: 0.2rem;
    border-radius: 9px;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.4rem;
    min-height: 2.35rem;
    border-radius: 8px;
    padding: 0.45rem 0.8rem;
    min-width: 0;
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  .durations button {
    flex: 1;
    font-size: 0.875rem;
    padding-inline: 0.3rem;
  }
  .secondary {
    border: 1px solid var(--border);
  }
  .durations button[aria-pressed='true'] {
    color: var(--accent);
    background: var(--surface);
    font-weight: 600;
    box-shadow: 0 1px 3px #12241d1c;
  }
  .stop,
  .warning {
    color: var(--danger);
  }
  .stop {
    margin-inline-start: auto;
  }
  .danger-button {
    background: var(--danger-fill, var(--danger));
    color: var(--danger-ink, var(--canvas));
  }
  @media (pointer: coarse) {
    button {
      min-height: 44px;
    }
  }
</style>
