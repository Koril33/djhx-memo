<script lang="ts">
  import Icon from './Icon.svelte';
  import { brandNames } from './lib/brand';
  import {
    categories,
    groups,
    sections,
    searchSettings,
    type Category,
  } from './lib/settings-navigation';
  import type { Language } from './lib/i18n';
  export let language: Language;
  export let selected: Category;
  export let navigate: (category: Category, target?: string, search?: boolean) => Promise<void>;
  export let version: string | undefined;
  export let sectionsLabel: string;
  let query = '';
  let active = 0;
  let field: HTMLInputElement;
  $: zh = language === 'zh-CN';
  $: searchLabel = zh ? '搜索设置' : 'Search settings';
  $: results = searchSettings(query, language);
  $: expanded = !!query.trim();

  export function clearSearch() {
    if (!query) return false;
    query = '';
    active = 0;
    field.focus();
    return true;
  }
  export function focusSearch() {
    field.focus();
    field.select();
  }
  function choose(index: number) {
    const result = results[index];
    if (!result) return;
    clearSearch();
    void navigate(result.category, result.id, true);
  }
  function handleKey(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229 || !expanded) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      choose(active);
    }
    if ((event.key === 'ArrowUp' || event.key === 'ArrowDown') && results.length) {
      event.preventDefault();
      active = (active + (event.key === 'ArrowUp' ? -1 : 1) + results.length) % results.length;
      document.getElementById('option-' + results[active].id)?.scrollIntoView({ block: 'nearest' });
    }
  }
</script>

<aside class="settings-side">
  <h2 id="settings-heading"><Icon name="settings" size={18} />{zh ? '设置' : 'Settings'}</h2>
  <div class="settings-search">
    <Icon name="search" size={16} />
    <input
      bind:this={field}
      bind:value={query}
      autocomplete="off"
      spellcheck="false"
      aria-label={searchLabel}
      placeholder={searchLabel}
      role="combobox"
      aria-autocomplete="list"
      aria-controls="setting-results"
      aria-expanded={expanded}
      aria-activedescendant={results[active] ? 'option-' + results[active].id : undefined}
      on:input={() => {
        active = 0;
      }}
      on:keydown={handleKey}
    />
    {#if query}<button aria-label={zh ? '清空搜索' : 'Clear search'} on:click={clearSearch}
        ><Icon name="x" size={16} /></button
      >{:else}<kbd>Ctrl K</kbd>{/if}
  </div>
  <div class="settings-results" hidden={!expanded}>
    <div role="listbox" id="setting-results" aria-label={searchLabel}>
      {#each results as result, i (result.id)}
        <button
          id={'option-' + result.id}
          role="option"
          aria-selected={i === active}
          tabindex="-1"
          on:click={() => choose(i)}
        >
          <span>{result.label}</span>
          <small>{categories[result.category][language]}</small>
        </button>
      {/each}
    </div>
    {#if expanded && !results.length}<p role="status">
        {zh ? '没有匹配的设置' : 'No matching settings'}
      </p>{/if}
  </div>
  <nav aria-label={sectionsLabel} hidden={expanded}>
    {#each groups as group, index (group.en)}
      <h3>{group[language]}</h3>
      {#each sections.filter((id) => categories[id].group === index) as id (id)}
        <button
          data-category={id}
          aria-current={id === selected ? 'page' : undefined}
          on:click={() => navigate(id)}
        >
          <Icon name={categories[id].icon} size={17} />{categories[id][language]}
        </button>
      {/each}
    {/each}
  </nav>
  <select
    class="compact-settings"
    aria-label={sectionsLabel}
    value={selected}
    on:change={(event) => {
      query = '';
      void navigate(event.currentTarget.value as Category);
    }}
  >
    {#each sections as id (id)}<option value={id}>{categories[id][language]}</option>{/each}
  </select>
  {#if version}<small class="settings-version">{brandNames[language]} · v{version}</small>{/if}
</aside>
