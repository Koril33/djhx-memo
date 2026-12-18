<script lang="ts">
  import { createTranslator, type Language } from './lib/i18n';
  import Icon from './Icon.svelte';
  export let language: Language;
  export let copy: boolean;
  export let onSelect: (copy: boolean) => void;
  $: t = createTranslator(language);
</script>

<div class="share-choices" role="group" aria-label={t('shareNote')}>
  <button
    type="button"
    data-testid="public-tab"
    aria-pressed={!copy}
    on:click={() => onSelect(false)}
  >
    <Icon name="globe" size={17} />{t('sharePublic')}
  </button>
  <button type="button" data-testid="copy-tab" aria-pressed={copy} on:click={() => onSelect(true)}>
    <Icon name="file-output" size={17} />{t('shareSnapshot')}
  </button>
</div>

<style>
  .share-choices {
    display: flex;
    align-items: stretch;
    gap: 0.25rem;
    border-bottom: 1px solid var(--border);
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.4rem;
    min-width: 0;
    padding: 0.55rem 0.6rem;
    font-weight: 550;
    color: var(--muted);
    border-radius: 0;
    border-bottom: 2px solid transparent;
    overflow-wrap: anywhere;
  }
  button[aria-pressed='true'] {
    color: var(--accent);
    border-bottom-color: var(--accent);
  }
</style>
