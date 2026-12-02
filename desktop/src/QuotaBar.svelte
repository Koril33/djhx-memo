<script lang="ts">
  import type { Translator } from './lib/i18n';
  export let used: number;
  export let limit: number;
  export let label: string;
  export let t: Translator;
  import { imageQuota } from './lib/imageQuota';
  $: quota = imageQuota(used, limit);
  $: full = quota?.full ?? false;
  $: warning = quota?.warning ?? false;
</script>

{#if quota}<div class="quota" class:full class:warning>
    <p>
      {label} · {t('spaceUsed', { used: quota.used, limit: quota.limit })}
      {full ? t('quotaFull') : warning ? t('quotaWarning') : ''}
    </p>
    <progress aria-label={label} max={Math.max(1, limit)} value={full ? Math.max(1, limit) : used}
    ></progress>
    {#if full || warning}<details>
        <summary>{t('spacePolicy')}</summary>
        <p>{t('spacePolicyText')}</p>
      </details>{/if}
  </div>{:else}<p>{label}: {t('spaceUnknown')}</p>{/if}

<style>
  .quota {
    --bar: #697783;
  }
  .quota.warning {
    --bar: #ad7617;
  }
  .quota.full {
    --bar: #c34343;
  }
  progress {
    width: 100%;
    height: 0.55rem;
    accent-color: var(--bar);
  }
  progress::-webkit-progress-value {
    background: var(--bar);
  }
  p {
    margin: 0.45rem 0;
  }
  summary {
    cursor: pointer;
  }
</style>
