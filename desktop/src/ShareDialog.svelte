<script module lang="ts">
  // A close/reopen must await an earlier write from this same native binding
  // before it can expose a link. Never reuse a link across capabilities.
  const writes = new Map<string, Promise<unknown>>();
</script>

<script lang="ts">
  import { onMount, onDestroy, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import ShareControls from './ShareControls.svelte';
  import ShareTabs from './ShareTabs.svelte';
  import CopyPanel from './CopyPanel.svelte';
  import { call, errorText, InvokeError } from './lib/bridge';
  import { createTranslator, type Language } from './lib/i18n';
  import type { PrepareCopy } from './lib/note-copy';
  import type { Preferences } from './lib/preferences';
  import type { Note, ShareState, ShareTarget } from './lib/types';
  export let target: ShareTarget;
  export let language: Language;
  export let timeZone: Preferences['timeZone'];
  export let notes: Note[];
  export let subtitle = '';
  export let paused = false;
  export let issue:
    'shareSaving' | 'shareSaveFailed' | 'shareReview' | 'shareAwaiting' | 'shareSyncFailed' | null =
    null;
  export let refreshNote: (() => Promise<void>) | undefined = undefined;
  export let snapshot:
    { source: string; title: string; unsaved: boolean; prepare: PrepareCopy } | undefined =
    undefined;
  export let onClose: () => void;
  $: t = createTranslator(language);
  const binding = { profile_id: target.profile, share_session: target.session };
  let rows: ShareState[] = [];
  let mounted = false;
  let busy = false;
  let error = '';
  let generation = 0;
  let verified = false;
  let verificationIssue: 'shareReview' | 'shareAwaiting' | null = null;
  let createdVersion = '';
  let copy = !target.session || (!!snapshot && (!target.note || (!!issue && !paused)));
  $: links = !!target.session && (!snapshot || !!target.note);
  $: warning = issue ?? verificationIssue;
  $: canPublish = verified && !warning && !paused;
  // Changing from pending to synced also changes which cloud revision can be
  // published. A previous read can still be in flight when that happens.
  let previous = '';
  $: scope =
    copy || !links
      ? 'private'
      : JSON.stringify([target.note?.id, target.note?.generation, paused, issue]);
  $: if (mounted) changeScope(scope);
  function changeScope(next: string) {
    if (next === previous) return;
    previous = next;
    if (next === 'private') reset();
    else void load();
  }
  function reset() {
    generation++;
    busy = false;
    verified = false;
    verificationIssue = null;
    rows = [];
    error = '';
  }
  async function load(manual = false) {
    reset();
    const id = generation;
    const current = () => mounted && id === generation;
    busy = true;
    try {
      const pending = writes.get(binding.share_session);
      if (pending) await pending.catch(() => {});
      if (!current()) return;
      if (manual && refreshNote) {
        await refreshNote();
        await tick();
        if (!current()) return;
      }
      const note = target.note;
      if (!note) {
        const next = await call<{ shares: ShareState[] }>({ action: 'share_list', ...binding });
        if (current()) rows = next.shares;
        return;
      }

      const request = { action: 'share_get', ...binding, note_id: note.id };
      // Unconfirmed edits must never prevent someone stopping a live link.
      // A management-only read cannot grant create or regenerate permission.
      if (!paused && !issue) {
        try {
          const row = await call<ShareState>({ ...request, expected_generation: note.generation });
          if (current()) {
            rows = [row];
            verified = row.note_id === note.id;
          }
          return;
        } catch (e) {
          if (!current()) return;
          if (!(e instanceof InvokeError)) throw e;
          if (e.detail.code === 'SHARE_SYNC_PENDING') verificationIssue = 'shareAwaiting';
          else if (['SHARE_STATE_CHANGED', 'SHARE_NOTE_UNAVAILABLE'].includes(e.detail.code))
            verificationIssue = 'shareReview';
          else throw e;
        }
      }
      const row = await call<ShareState>(request);
      if (current()) rows = [row];
    } catch (e) {
      if (current()) error = errorText(e, language);
    } finally {
      if (current()) busy = false;
    }
  }
  async function write(row: ShareState, op: 'create' | 'rotate' | 'revoke', lifetime: number) {
    if (busy || !mounted || copy || writes.has(binding.share_session) || !rows.includes(row))
      return;
    if (op !== 'revoke' && (!canPublish || !target.note || row.note_id !== target.note.id)) return;
    const id = ++generation;
    busy = true;
    rows = [];
    verified = false;
    try {
      const writing = call<ShareState>({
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
      writes.set(binding.share_session, writing);
      const result = await writing;
      if (mounted && id === generation) createdVersion = result.share ? result.version : '';
    } catch (e) {
      if (mounted && id === generation) error = errorText(e, language);
      return;
    } finally {
      writes.delete(binding.share_session);
      if (mounted && id === generation) busy = false;
    }
    if (mounted && id === generation) await load();
  }
  onMount(() => {
    mounted = true;
  });
  onDestroy(() => {
    mounted = false;
  });
</script>

<div class="shell">
  <header>
    <div class="heading">
      <h2 id="share-heading">{t(snapshot ? 'shareNote' : 'shareManage')}</h2>
      {#if !copy}
        <button
          type="button"
          class="icon-button"
          disabled={busy}
          aria-label={t('shareRefresh')}
          title={t('shareRefresh')}
          on:click={() => load(true)}
        >
          <Icon name="refresh-cw" size={17} />
        </button>
      {/if}
      <button
        type="button"
        class="icon-button"
        aria-label={t('close')}
        title={t('close')}
        on:click={onClose}><Icon name="x" size={20} /></button
      >
    </div>
    <p title={snapshot?.title ?? subtitle}>{snapshot?.title ?? subtitle}</p>
  </header>
  {#if snapshot && links}
    <ShareTabs {language} {copy} onSelect={(value) => (copy = value)} />
  {/if}
  <section class="body" aria-busy={busy}>
    {#if copy && snapshot}
      {#if snapshot.unsaved}<p class="message">{t('copyUnsaved')}</p>{/if}
      <CopyPanel {language} source={snapshot.source} prepare={snapshot.prepare} />
    {:else}
      {#if paused}<p class="message">{t('sharePaused')}</p>
      {:else if snapshot && warning}<p role="status" class="message">{t(warning)}</p>{/if}
      {#if busy}<div class="skeleton" role="status" aria-label={t('shareLoading')}></div>
      {:else if error}<p role="alert">{error}</p>
        <button type="button" class="retry" on:click={() => load(true)}>{t('retry')}</button>
      {:else}
        <ul>
          {#each rows as row (row.note_id)}
            <li>
              {#if !target.note}
                <strong>{notes.find((n) => n.id === row.note_id)?.title ?? row.note_id}</strong>
              {/if}
              <ShareControls
                {language}
                {timeZone}
                {row}
                {paused}
                {busy}
                single={!!snapshot}
                imageHelp={createdVersion !== row.version &&
                  !!snapshot?.source.includes('djhx:attachment/sha256/')}
                {canPublish}
                onWrite={(op, lifetime) => void write(row, op, lifetime)}
              />
            </li>
          {:else}<li class="message">{t('shareEmpty')}</li>{/each}
        </ul>
      {/if}
    {/if}
  </section>
</div>

<style>
  /* Resolve the link into the space below the tabs, without shifting
     a tab between pointerdown and pointerup. The backdrop has 24px padding. */
  :global(.import-dialog.share-sheet) {
    align-self: start;
    margin-block-start: max(0px, calc(50vh - 17rem - 24px));
    width: min(31rem, calc(100vw - 2rem));
    padding: clamp(1rem, 3.5vw, 1.375rem);
    border-radius: 14px;
  }
  .shell {
    max-height: min(80vh, calc(100vh - 6rem));
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }
  :global(.import-dialog.share-sheet) .shell {
    /* Use the remaining viewport below the fixed tab strip. Reserve
       space for the dialog padding and the bottom of the backdrop. */
    max-height: min(calc(50vh + 12rem), calc(100vh - 6rem));
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }
  .heading h2 {
    margin: 0 auto 0 0;
    font-size: 1.18rem;
    font-weight: 600;
  }
  .body {
    overflow: auto;
    padding: 0.2rem;
    margin: -0.2rem;
    min-width: 0;
  }
  header p {
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
    margin: 0.05rem 0 0;
    color: var(--muted);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.6rem;
  }
  li + li {
    border-top: 1px solid var(--border);
    margin-top: 1rem;
    padding-top: 1rem;
  }
  strong {
    overflow-wrap: anywhere;
  }
  .message,
  [role='alert'] {
    color: var(--muted);
    margin: 0 0 0.75rem;
    overflow-wrap: anywhere;
  }
  [role='alert'] {
    color: var(--danger);
  }
  .retry {
    border: 1px solid var(--border);
    padding: 0.4rem 0.75rem;
    border-radius: 7px;
  }
  .skeleton {
    background: currentColor;
    opacity: 0.12;
    border-radius: 6px;
    height: 4rem;
  }
</style>
