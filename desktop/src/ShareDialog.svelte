<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { call, errorText } from './lib/bridge';
  import { createTranslator, type Language } from './lib/i18n';
  import { formatTime, type Preferences } from './lib/preferences';
  import type { Note, ShareState, ShareTarget } from './lib/types';

  export let target: ShareTarget;
  export let language: Language;
  export let timeZone: Preferences['timeZone'];
  export let notes: Note[];
  export let onClose: () => void;

  $: t = createTranslator(language);
  const binding = { profile_id: target.profile, share_session: target.session };
  let rows: ShareState[] = [];
  let busy = true;
  let closed = false;
  let failed = false;
  let error = '';
  let copied = false;
  let lifetime = 604800;
  let confirmation: 'create' | 'rotate' | null = null;

  async function requestRows(): Promise<ShareState[]> {
    const note = target.note;
    if (note) {
      return [
        await call<ShareState>({
          action: 'share_get',
          ...binding,
          note_id: note.id,
          expected_generation: note.generation,
        }),
      ];
    }
    return (await call<{ shares: ShareState[] }>({ action: 'share_list', ...binding })).shares;
  }

  async function refresh(): Promise<void> {
    busy = true;
    failed = false;
    error = '';
    copied = false;
    confirmation = null;
    try {
      const current = await requestRows();
      if (!closed) rows = current;
    } catch (cause) {
      if (!closed) {
        failed = true;
        rows = [];
        error = errorText(cause, language);
      }
    } finally {
      if (!closed) busy = false;
    }
  }

  async function write(row: ShareState, operation: 'create' | 'rotate' | 'revoke'): Promise<void> {
    busy = true;
    copied = false;
    confirmation = null;
    error = '';
    try {
      await call<ShareState>({
        action: 'share_write',
        ...binding,
        note_id: row.note_id,
        operation,
        request_id: crypto.randomUUID(),
        expected_version: row.version,
        ...(operation === 'revoke'
          ? {}
          : {
              expected_note_rev: row.note_rev,
              expected_generation: target.note?.generation,
              expires_in: lifetime,
            }),
      });
      if (!closed) await refresh();
    } catch (cause) {
      if (!closed) {
        failed = true;
        rows = [];
        error = errorText(cause, language);
      }
    } finally {
      if (!closed) busy = false;
    }
  }

  async function copy(url: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(url);
      if (!closed) copied = true;
    } catch (cause) {
      if (!closed) error = errorText(cause, language);
    }
  }

  onMount(() => {
    void refresh();
  });
  onDestroy(() => {
    closed = true;
    rows = [];
  });
</script>

<h2 id="share-heading">{t(target.note ? 'shareNote' : 'shareManage')}</h2>
{#if target.note}<p class="title">{target.note.title}</p>{/if}
{#if error}<p role="alert">{error}</p>{/if}
{#if failed}<p>{t('shareUnknown')}</p>{/if}
{#if copied}<p role="status">{t('shareCopied')}</p>{/if}
{#if !busy && !failed && rows.every((row) => !row.share)}
  <p>{t('shareEmpty')}</p>
{/if}
<div class="rows" aria-busy={busy}>
  {#each rows as row (row.note_id)}
    <article>
      {#if !target.note}
        <strong>{notes.find((note) => note.id === row.note_id)?.title ?? row.note_id}</strong>
      {/if}
      {#if row.share}
        <p class="link">{row.share.url}</p>
        <p>
          {t('shareUntil', { time: formatTime(row.share.expires_at, language, timeZone, '—') })}
        </p>
        <div class="actions">
          <button
            disabled={busy}
            on:click={() => {
              if (row.share) void copy(row.share.url);
            }}
          >
            {t('shareCopy')}
          </button>
          <button disabled={busy} on:click={() => write(row, 'revoke')}>{t('shareRevoke')}</button>
        </div>
      {/if}
      {#if target.note}
        <label
          >{t('shareExpires')}
          <select bind:value={lifetime} disabled={busy}>
            <option value={86400}>{t('shareDays', { days: 1 })}</option>
            <option value={604800}>{t('shareDays', { days: 7 })}</option>
            <option value={2592000}>{t('shareDays', { days: 30 })}</option>
          </select>
        </label>
        {#if confirmation}
          <p>{t('shareConfirm')}</p>
          {#if confirmation === 'rotate'}<p>{t('shareResetConfirm')}</p>{/if}
          <button
            disabled={busy}
            on:click={() => {
              if (confirmation) void write(row, confirmation);
            }}
          >
            {t(confirmation === 'rotate' ? 'shareRotate' : 'shareCreate')}
          </button>
        {:else}
          <button
            disabled={busy}
            on:click={() => {
              confirmation = row.share ? 'rotate' : 'create';
            }}
          >
            {t(row.share ? 'shareRotate' : 'shareCreate')}
          </button>
        {/if}
      {/if}
    </article>
  {/each}
</div>
<div class="actions bottom">
  <button disabled={busy} on:click={refresh}>{t('shareRefresh')}</button>
  <button on:click={onClose}>{t('cancel')}</button>
</div>

<style>
  .rows {
    max-height: 55vh;
    overflow: auto;
  }
  article {
    padding: 0.65rem 0;
    border-bottom: 1px solid var(--border);
  }
  .link,
  .title,
  strong {
    overflow-wrap: anywhere;
  }
  .link {
    user-select: text;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0.5rem 0;
  }
  .bottom {
    justify-content: flex-end;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0.5rem 0.5rem 0.5rem 0;
  }
</style>
