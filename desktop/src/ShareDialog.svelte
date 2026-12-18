<script module lang="ts">
  // A close/reopen must await an earlier write from this same native binding
  // before it can expose a link. Never reuse a link across capabilities.
  const writes = new Map<string, Promise<unknown>>();
</script>

<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import ShareControls from './ShareControls.svelte';
  import ShareTabs from './ShareTabs.svelte';
  import CopyPanel from './CopyPanel.svelte';
  import { call, errorText } from './lib/bridge';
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
  export let canPublish = false;
  export let snapshot:
    { source: string; title: string; unsaved: boolean; prepare: PrepareCopy } | undefined =
    undefined;
  export let onClose: () => void;
  $: t = createTranslator(language);
  const binding = { profile_id: target.profile, share_session: target.session };
  let rows: ShareState[] = [];
  let closed = false;
  let busy = false;
  let error = '';
  let generation = 0;
  const links = !!target.session && (!snapshot || !!target.note);
  let copy = !links || (!!snapshot && !canPublish && !paused);
  function select(value: boolean) {
    if (value === copy) return;
    copy = value;
    if (copy) {
      generation++;
      busy = false;
      rows = [];
      error = '';
    } else void load();
  }
  async function load() {
    if (busy || !links || copy) return;
    const id = ++generation;
    busy = true;
    error = '';
    rows = [];
    try {
      const pending = writes.get(binding.share_session);
      if (pending) await pending.catch(() => {});
      if (closed || id !== generation) return;
      // Reading or stopping an existing link must work even when local
      // edits haven't synced yet. Writes still bind the exact generation.
      const note = target.note;
      const next = note
        ? [await call<ShareState>({ action: 'share_get', ...binding, note_id: note.id })]
        : (await call<{ shares: ShareState[] }>({ action: 'share_list', ...binding })).shares;
      if (!closed && id === generation) rows = next;
    } catch (e) {
      if (!closed && id === generation) error = errorText(e, language);
    } finally {
      if (!closed && id === generation) busy = false;
    }
  }
  async function write(row: ShareState, op: 'create' | 'rotate' | 'revoke', lifetime: number) {
    if (busy || closed || copy || writes.has(binding.share_session) || !rows.includes(row)) return;
    if (op !== 'revoke' && (paused || !canPublish || !target.note)) return;
    const id = ++generation;
    busy = true;
    rows = [];
    try {
      const writing = call({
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
      await writing;
    } catch (e) {
      if (!closed && id === generation) error = errorText(e, language);
      return;
    } finally {
      writes.delete(binding.share_session);
      if (!closed && id === generation) busy = false;
    }
    if (!closed && id === generation) await load();
  }
  onMount(() => {
    if (!copy) void load();
  });
  onDestroy(() => {
    closed = true;
  });
</script>

<div class="shell">
  <header>
    <h2 id="share-heading">{t(snapshot ? 'shareNote' : 'shareManage')}</h2>
    <p title={snapshot?.title ?? subtitle}>{snapshot?.title ?? subtitle}</p>
  </header>
  {#if snapshot && links}
    <ShareTabs {language} {copy} onSelect={select} />
  {/if}
  <section class="body" aria-busy={busy}>
    {#if copy && snapshot}
      {#if snapshot.unsaved}<p class="message">{t('copyUnsaved')}</p>{/if}
      <CopyPanel {language} source={snapshot.source} prepare={snapshot.prepare} />
    {:else}
      {#if paused}<p class="message">{t('sharePaused')}</p>
      {:else if snapshot && !canPublish}<p class="message">{t('sharePending')}</p>{/if}
      {#if busy}<div class="skeleton" role="status" aria-label={t('shareLoading')}></div>
      {:else if error}<p role="alert">{error}</p>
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
                canPublish={!!target.note && canPublish}
                onWrite={(op, lifetime) => void write(row, op, lifetime)}
              />
            </li>
          {:else}<li class="message">{t('shareEmpty')}</li>{/each}
        </ul>
      {/if}
    {/if}
  </section>
  <footer>
    {#if !copy}
      <button disabled={busy} on:click={load}>{t(error ? 'retry' : 'shareRefresh')}</button>
    {/if}
    <button on:click={onClose}>{t('close')}</button>
  </footer>
</div>

<style>
  .shell {
    width: min(30rem, 100%);
    max-height: 76vh;
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
  }
  .body {
    min-height: min(12rem, 26vh);
    overflow: auto;
    padding: 0.25rem 0.15rem;
  }
  header p {
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
    margin: 0.2rem 0;
    color: var(--muted);
  }
  h2 {
    margin: 0;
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
  footer {
    display: flex;
    align-items: center;
    gap: 1rem;
    justify-content: space-between;
  }
  footer button:last-child {
    margin-inline-start: auto;
  }
  footer button {
    padding: 0.45rem 0.6rem;
  }
  .message {
    color: var(--muted);
    margin: 0 0 0.75rem;
  }
  .skeleton {
    background: currentColor;
    opacity: 0.12;
    width: 80%;
    height: 2rem;
    border-radius: 0.35rem;
  }
</style>
