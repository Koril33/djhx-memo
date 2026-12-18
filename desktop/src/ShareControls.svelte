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
      <input
        type="text"
        readonly
        value={row.share.url}
        aria-label={t('sharePublic')}
        on:focus={(e) => e.currentTarget.select()}
      />
      <small
        >{t('shareUntil', { time: formatTime(row.share.expires_at, language, timeZone, '—') })} · {zone}</small
      >
      {#if !paused && single}<p>{t('shareOldLink')}</p>{/if}
    {/if}
    <div class="actions">
      {#if !paused}
        <button type="button" class="primary-button" disabled={locked} on:click={copy}
          ><Icon name="copy" size={16} />{t('shareCopy')}</button
        >
        {#if single || onReview}
          <button
            type="button"
            data-share-edit="rotate"
            class="secondary"
            disabled={locked || !canPublish}
            on:click={(e) => review('rotate', e)}>{t('shareRotate')}</button
          >
        {/if}
      {/if}
      <button
        type="button"
        data-share-edit="revoke"
        class="stop"
        disabled={locked}
        on:click={(e) => review('revoke', e)}>{t('shareRevoke')}</button
      >
    </div>
    {#if copied !== null && !unknown}<p role="status">
        {t(copied ? 'shareCopied' : 'shareCopyFailure')}
      </p>{/if}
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
    gap: 0.7rem;
    min-width: 0;
    width: 100%;
  }
  input {
    min-width: 0;
    width: 100%;
    font: inherit;
    padding: 0.6rem;
    border: 1px solid var(--border);
    border-radius: 6px;
    color: inherit;
    background: transparent;
    user-select: text;
  }
  p,
  small {
    margin: 0;
    text-align: start;
    line-height: 1.55;
    color: var(--muted);
    overflow-wrap: anywhere;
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
  .actions,
  .durations {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.45rem;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.4rem;
    min-height: 2.25rem;
    border-radius: 6px;
    padding: 0.45rem 0.7rem;
  }
  .durations button,
  .secondary {
    border: 1px solid var(--border);
  }
  .durations button[aria-pressed='true'] {
    color: var(--accent);
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
  }
  .actions {
    margin-top: 0.35rem;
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
</style>
