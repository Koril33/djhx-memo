<script lang="ts">
  import Icon from './Icon.svelte';
  import { call } from './lib/bridge';
  import QuotaBar from './QuotaBar.svelte';
  import type { Translator } from './lib/i18n';
  export let profile: string;
  export let local = false;
  export let t: Translator;
  type Usage =
    | { local_bytes: number }
    | {
        pending_bytes: number;
        pending_limit_bytes: number;
        cloud: { stored_bytes: number; quota_bytes: number; uploads_enabled: boolean } | null;
      };
  let revision = 0;
  function load(id: string, isLocal: boolean, revision: number) {
    void revision; // Keep explicit reactive invalidation after deleting local images.
    return call<Usage>({
      action: isLocal ? 'local_image_usage' : 'attachment_usage',
      profile_id: id,
    });
  }
  $: result = load(profile, local, revision);
</script>

<section aria-label={t('imageCapacity')}>
  <div class="account-section-heading">
    <h3>{t('imageCapacity')}</h3>
    <button class="text-button" on:click={() => revision++}
      ><Icon name="refresh-cw" size={15} />{t('refreshUsage')}</button
    >
  </div>
  {#await result}<p aria-busy="true">…</p>
  {:then usage}
    {#if 'local_bytes' in usage}<p>
        {t('localImageBytes', { size: `${(usage.local_bytes / 1e6).toFixed(1)} MB` })}
      </p>
    {:else}
      {#if usage.cloud}<QuotaBar
          {t}
          label={t('cloudImages')}
          used={usage.cloud.stored_bytes}
          limit={usage.cloud.quota_bytes}
        />
        {#if !usage.cloud.uploads_enabled}<p>{t('uploadsPaused')}</p>{/if}
      {:else}<p>{t('cloudImages')}: {t('spaceUnknown')}</p>{/if}
      <QuotaBar
        {t}
        label={t('pendingImages')}
        used={usage.pending_bytes}
        limit={usage.pending_limit_bytes}
      />
    {/if}
  {:catch}<p>{t('spaceUnknown')}</p>{/await}
</section>

<style>
  .text-button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
