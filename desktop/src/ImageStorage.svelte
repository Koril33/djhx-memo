<script lang="ts">
  import { call } from './lib/bridge';
  import type { Translator } from './lib/i18n';
  export let profile: string;
  export let t: Translator;
  type Usage = { pending_bytes: number; pending_limit_bytes: number; cloud: null | { stored_bytes: number; quota_bytes: number; uploads_enabled: boolean } };
  let revision = 0;
  function load(id: string, _revision: number) { return call<Usage>({action:'attachment_usage', profile_id:id}); }
  $: result = load(profile, revision);
  const size = (n: number) => n < 1024 ? `${n} B` : n < 1048576 ? `${Math.floor(n/1024)} KiB` : `${Math.floor(n/1048576*10)/10} MiB`;
  function remaining(used: number, limit: number) { return t('spaceRemaining', {free:size(Math.max(0,limit-used)), limit:size(limit)}); }
</script>
<section aria-label={t('imageCapacity')}>
  <h3>{t('imageCapacity')}</h3>
  {#await result}
    <p aria-busy="true">…</p>
  {:then usage}
    <p>{t('cloudImages')}: {usage.cloud ? remaining(usage.cloud.stored_bytes, usage.cloud.quota_bytes) : t('spaceUnknown')}</p>
    {#if usage.cloud && !usage.cloud.uploads_enabled}<p>{t('uploadsPaused')}</p>{/if}
    <p>{t('pendingImages')}: {remaining(usage.pending_bytes, usage.pending_limit_bytes)}</p>
    <button on:click={() => revision++}>{t('refresh')}</button>
  {:catch}
    <p>{t('spaceUnknown')}</p><button on:click={() => revision++}>{t('refresh')}</button>
  {/await}
</section>
