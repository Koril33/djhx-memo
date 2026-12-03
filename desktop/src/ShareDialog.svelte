<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import Icon from './Icon.svelte';
  import { call, errorText } from './lib/bridge';
  import { createTranslator, type Language } from './lib/i18n';
  import { formatTime, type Preferences } from './lib/preferences';
  import type { Note, ShareState, ShareTarget } from './lib/types';
  export let target: ShareTarget;
  export let language: Language;
  export let timeZone: Preferences['timeZone'];
  export let notes: Note[];
  export let subtitle = '';
  export let onClose: () => void;
  $: t = createTranslator(language);
  const binding = { profile_id: target.profile, share_session: target.session };
  let rows: ShareState[] = [];
  let closed = false;
  let busy = true;
  let error = '';
  let copied = false;
  let lifetime = 604800;
  type Op = 'create' | 'rotate' | 'revoke';
  let confirm: { row: ShareState; op: Op } | null = null;
  async function load() {
    busy = true;
    error = '';
    confirm = null;
    try {
      const note = target.note;
      const next = note
        ? [
            await call<ShareState>({
              action: 'share_get',
              ...binding,
              note_id: note.id,
              expected_generation: note.generation,
            }),
          ]
        : (await call<{ shares: ShareState[] }>({ action: 'share_list', ...binding })).shares;
      if (!closed) rows = next;
    } catch (e) {
      if (!closed) {
        rows = [];
        error = errorText(e, language);
      }
    } finally {
      if (!closed) busy = false;
    }
  }
  async function write() {
    if (!confirm || busy) return;
    const { row, op } = confirm;
    busy = true;
    confirm = null;
    copied = false;
    try {
      await call({
        action: 'share_write',
        ...binding,
        note_id: row.note_id,
        operation: op,
        request_id: crypto.randomUUID(),
        expected_version: row.version,
        ...(op === 'revoke'
          ? {}
          : {
              expected_note_rev: row.note_rev,
              expected_generation: target.note?.generation,
              expires_in: lifetime,
            }),
      });
      if (!closed) await load();
    } catch (e) {
      if (!closed) {
        rows = [];
        error = errorText(e, language);
        busy = false;
      }
    }
  }
  async function copy(url: string) {
    try {
      await navigator.clipboard.writeText(url);
      if (!closed) copied = true;
    } catch (e) {
      if (!closed) error = errorText(e, language);
    }
  }
  const key = (op: Op) =>
    op === 'create' ? 'shareCreate' : op === 'revoke' ? 'shareRevoke' : 'shareRotate';
  onMount(() => {
    void load();
  });
  onDestroy(() => {
    closed = true;
  });
</script>

<div class="shell">
  <header>
    <h2 id="share-heading">{t(target.note ? 'shareNote' : 'shareManage')}</h2>
    <p title={target.note?.title ?? subtitle}>{target.note?.title ?? subtitle}</p>
  </header>
  <section class="body" aria-busy={busy}>
    {#if busy}<div class="skeleton" role="status" aria-label={t('shareLoading')}></div>
    {:else if error}<p role="alert">{error}</p>
      <button on:click={load}>{t('retry')}</button>
    {:else if confirm}
      <p>{confirm.op === 'revoke' ? t('stopShareConfirm') : t('shareConfirm')}</p>
      {#if confirm.op === 'rotate'}<p>{t('shareResetConfirm')}</p>{/if}
    {:else}
      {#if !rows.length}<p>{t('shareEmpty')}</p>{/if}
      {#each rows as row (row.note_id)}<article>
          {#if !target.note}<strong
              >{notes.find((n) => n.id === row.note_id)?.title ?? row.note_id}</strong
            >{/if}
          {#if row.share}<p class="link">{row.share.url}</p>
            <small
              >{t('shareUntil', {
                time: formatTime(row.share.expires_at, language, timeZone, '—'),
              })}</small
            >
            <div class="actions">
              <button class="primary-button" on:click={() => row.share && copy(row.share.url)}
                ><Icon name="copy" size={16} />{t('shareCopy')}</button
              ><button class="danger" on:click={() => (confirm = { row, op: 'revoke' })}
                >{t('shareRevoke')}</button
              >
            </div>
          {:else}<p>{t('shareEmpty')}</p>{/if}
          {#if target.note}<fieldset>
              <legend>{t('shareExpires')}</legend>{#each [1, 7, 30] as days (days)}<button
                  aria-pressed={lifetime === days * 86400}
                  on:click={() => (lifetime = days * 86400)}>{t('shareDays', { days })}</button
                >{/each}
            </fieldset>
            <button
              class:primary-button={!row.share}
              on:click={() => (confirm = { row, op: row.share ? 'rotate' : 'create' })}
              >{t(row.share ? 'shareRotate' : 'shareCreate')}</button
            >{/if}
        </article>{/each}{#if copied}<p role="status">{t('shareCopied')}</p>{/if}{/if}
  </section>
  <footer>
    {#if confirm}<button on:click={() => (confirm = null)}>{t('cancel')}</button><button
        class:danger={confirm.op === 'revoke'}
        class:primary-button={confirm.op !== 'revoke'}
        on:click={write}>{t(key(confirm.op))}</button
      >{:else}<button on:click={onClose}>{t('close')}</button>{/if}
  </footer>
</div>

<style>
  .shell {
    width: min(28rem, 100%);
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }
  .body {
    min-height: min(15rem, 35vh);
    max-height: 55vh;
    overflow: auto;
  }
  header p {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin: 0.3rem 0;
    color: var(--muted);
  }
  h2 {
    margin: 0;
  }
  .actions,
  footer,
  fieldset {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
    align-items: center;
  }
  footer {
    justify-content: flex-end;
  }
  .danger {
    color: var(--danger, #bd4646);
  }
  fieldset {
    border: none;
    margin: 0.75rem 0;
    padding: 0;
  }
  button[aria-pressed='true'] {
    outline: 2px solid currentColor;
  }
  .link {
    overflow-wrap: anywhere;
    user-select: text;
  }
  article + article {
    border-top: 1px solid var(--border);
    margin-top: 1rem;
  }
  .skeleton {
    background: currentColor;
    opacity: 0.12;
    width: 80%;
    height: 2rem;
    border-radius: 0.35rem;
  }
</style>
