<script module lang="ts">
  import { writable } from 'svelte/store';
  interface Category {
    category: string;
    path: string | null;
    source: string;
    readable: boolean;
    writable: boolean;
    bytes: number | null;
    backup_scope: string;
  }

  interface Overview {
    registered: boolean;
    locations_revision: string | null;
    categories: Category[];
    datasets_total: number;
    retired_sources: number;
  }

  const busy = writable(false);
  const feedback = writable('');
  const error = writable(false);
  const overview = writable<Overview | null>(null);
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { native } from './lib/bridge';

  export let language: string;
  export let flush: () => Promise<unknown>;

  type Change =
    'move_data' | 'open_data' | 'new_data' | 'move_config' | 'move_state' | 'move_cache';

  const labels: Record<string, [string, string]> = {
    title: ['Storage overview', '存储总览'],
    refresh: ['Refresh', '刷新'],
    open: ['Open folder', '打开目录'],
    copy: ['Copy path', '复制路径'],
    copied: ['Path copied', '路径已复制'],
    report: ['Export storage manifest', '导出存储清单'],
    paths: ['Include actual paths', '包含实际路径'],
    reportSaved: ['Storage manifest exported', '存储清单已导出'],
    data: ['Notes and attachments', '笔记和附件'],
    config: ['Preferences', '偏好'],
    state: ['Device state', '设备状态'],
    cache: ['Rebuildable cache', '可重建缓存'],
    bootstrap: ['Location registry and update safety anchor', '位置登记与更新安全锚'],
    updates: ['Downloaded update packages', '下载的更新包'],
    framework: ['WebView data', 'WebView 数据'],
    credentials: ['System credential service', '系统凭据服务'],
    backup_target: ['Backup destination', '备份目标'],
    saved: ['Saved choice', '已保存目录'],
    platform_default: ['Platform default', '平台默认'],
    fixed_bootstrap: ['Fixed platform location', '固定引导位置'],
    derived: ['Derived from the cache location', '由缓存目录确定'],
    platform: ['Platform managed', '平台管理'],
    user_choice: ['User-selected under backup settings', '在备份设置中选择'],
    readable: ['Readable', '可读取'],
    writable: ['Writable', '可写入'],
    unavailable: ['Unavailable', '不可用'],
    notes: ['Included in full backup', '完整备份包含'],
    preferences_optional: ['Optional in full backup', '完整备份可选'],
    excluded: ['Excluded from full backup', '完整备份排除'],
    move_data: ['Move the current dataset', '迁移当前数据'],
    open_data: ['Open a registered data folder', '打开已登记数据目录'],
    new_data: ['Create a new dataset', '创建新数据目录'],
    advanced: ['Advanced locations', '高级目录'],
    advancedHint: [
      'The location registry stays in the default state folder. On Linux, launching with a different XDG state root selects a different registry.',
      '位置登记保存在默认状态目录。Linux 下使用不同的 XDG 状态根启动会选择另一份位置登记。',
    ],
    move_config: ['Move preferences', '迁移偏好目录'],
    move_state: ['Move device state', '迁移设备状态目录'],
    move_cache: ['Change cache folder', '修改缓存目录'],
    inspect: ['Inspect local registry', '检查本机登记'],
    storageUnavailable: [
      'Storage locations are unavailable. Inspect the registry before making changes.',
      '无法读取存储定位。请先检查本机登记。',
    ],
    untrusted: [
      'This directory is unregistered or retired. Use backup and restore to recover a separate copy.',
      '此目录未登记或已退役。请通过备份恢复访问独立副本。',
    ],
    expired: [
      'The confirmation expired. Select the directory again.',
      '确认已过期，请重新选择目录。',
    ],
    changed: [
      'The location selection changed. Refresh and select the directory again.',
      '位置选择已变化，请刷新后重新选择。',
    ],
    unsafe: [
      'Select a local directory on a supported filesystem, outside the app’s existing roots.',
      '请选择现有应用目录之外、位于受支持本机文件系统上的目录。',
    ],
    targetExists: [
      'The destination already exists. Choose a new folder.',
      '目标已存在，请重新选择。',
    ],
    full: ['The destination has insufficient free space.', '目标位置的可用空间不足。'],
    busy: [
      'Storage is busy. Try again after the current operation finishes.',
      '存储正忙，请在当前操作完成后重试。',
    ],
    recovery: [
      'The location needs recovery. Preserve both folders.',
      '目录切换需要恢复，请保全两侧目录。',
    ],
    failure: ['The storage operation could not finish.', '存储操作未完成。'],
  };

  const changes: Change[] = ['move_data', 'open_data', 'new_data'];
  const advancedChanges: Change[] = ['move_config', 'move_state', 'move_cache'];
  const errorMessages: Record<string, string> = {
    STORAGE_UNTRUSTED_COPY: 'untrusted',
    STORAGE_CONTEXT_CHANGED: 'changed',
    STORAGE_PLAN_EXPIRED: 'expired',
    STORAGE_PATH_UNSAFE: 'unsafe',
    STORAGE_NO_SPACE: 'full',
    STORAGE_TARGET_EXISTS: 'targetExists',
    STORAGE_BUSY: 'busy',
    STORAGE_RECOVERY_REQUIRED: 'recovery',
  };

  let includePaths = false;

  $: chinese = language.startsWith('zh');
  const translator = (translated: boolean) => (key: string) =>
    labels[key]?.[translated ? 1 : 0] ?? key;
  $: t = translator(chinese);

  async function run(action: () => Promise<void>): Promise<void> {
    if ($busy) return;
    $busy = true;
    $feedback = '';
    $error = false;
    try {
      await action();
    } catch (cause) {
      $feedback = errorMessages[String(cause)] ?? 'failure';
      $error = true;
    } finally {
      $busy = false;
    }
  }

  async function refresh(): Promise<void> {
    if ($busy) return;
    $busy = true;
    try {
      $overview = await native<Overview>('storage_overview');
    } catch {
      $overview = null;
      $feedback = 'failure';
      $error = true;
    } finally {
      $busy = false;
    }
  }

  async function choose(change: Change): Promise<void> {
    const expectedRevision = $overview?.locations_revision;
    if (!expectedRevision) return;
    await run(async () => {
      await flush();
      await native<boolean>('change_storage_directory', { change, expectedRevision });
    });
  }

  function formattedBytes(value: number): string {
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
    const index =
      value > 0 ? Math.min(Math.floor(Math.log(value) / Math.log(1024)), units.length - 1) : 0;
    return (
      new Intl.NumberFormat(chinese ? 'zh-CN' : 'en', { maximumFractionDigits: 1 }).format(
        value / 1024 ** index,
      ) +
      ' ' +
      units[index]
    );
  }

  let loading = Promise.resolve();
  export function whenLoaded() {
    return loading;
  }
  onMount(() => {
    loading = refresh();
  });
</script>

<section
  class="storage"
  data-option="locations"
  data-fallback
  tabindex="-1"
  aria-busy={$busy}
  aria-label={t('title')}
>
  <div class="storage-heading">
    <h3>{t('title')}</h3>
    <button on:click={() => void refresh()} disabled={$busy}>{t('refresh')}</button>
  </div>
  {#if $overview}
    {#if !$overview.registered}<p role="alert">{t('storageUnavailable')}</p>{/if}
    <ul class="storage-list">
      {#each $overview.categories as row (row.category)}
        <li>
          <strong>{t(row.category)}</strong>
          <span>{t(row.source)} · {t(row.backup_scope)}</span>
          {#if row.path}
            <code>{row.path}</code>
            <span>
              {row.readable ? t('readable') : t('unavailable')}
              {row.writable ? ' · ' + t('writable') : ''}
              · {row.bytes === null ? t('unavailable') : formattedBytes(row.bytes)}
            </span>
            <div class="storage-actions">
              <button
                disabled={$busy || !row.readable}
                on:click={() =>
                  void run(async () => {
                    await native('open_storage_directory', { category: row.category });
                  })}>{t('open')}</button
              >
              <button
                disabled={$busy}
                on:click={() =>
                  void run(async () => {
                    if (!row.path) return;
                    await navigator.clipboard.writeText(row.path);
                    $feedback = 'copied';
                  })}>{t('copy')}</button
              >
            </div>
          {/if}
        </li>
      {/each}
    </ul>
    {#if $overview.registered}
      <div class="storage-actions">
        {#each changes as change (change)}
          <button data-option={change} disabled={$busy} on:click={() => void choose(change)}
            >{t(change)}</button
          >
        {/each}
      </div>
      <details>
        <summary>{t('advanced')}</summary>
        <p>{t('advancedHint')}</p>
        <div class="storage-actions">
          {#each advancedChanges as change (change)}
            <button data-option={change} disabled={$busy} on:click={() => void choose(change)}
              >{t(change)}</button
            >
          {/each}
        </div>
      </details>
    {/if}
    <div class="storage-actions" data-option="manifest" tabindex="-1">
      <button
        disabled={$busy}
        on:click={() =>
          void run(async () => {
            if (await native<boolean>('export_storage_manifest', { includePaths }))
              $feedback = 'reportSaved';
          })}>{t('report')}</button
      >
      <label
        ><input type="checkbox" bind:checked={includePaths} disabled={$busy} /> {t('paths')}</label
      >
      <button
        disabled={$busy}
        on:click={() =>
          void run(async () => {
            await native('inspect_native_storage');
          })}
      >
        {t('inspect')}
      </button>
    </div>
  {/if}
  {#if $feedback}<div role={$error ? 'alert' : 'status'}>{t($feedback)}</div>{/if}
</section>

<style>
  .storage {
    display: grid;
    gap: 0.75rem;
  }
  .storage-heading,
  .storage-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
  .storage-heading {
    justify-content: space-between;
  }
  h3 {
    margin: 0;
  }
  .storage-list {
    display: grid;
    gap: 0.75rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: 0.25rem;
    border-bottom: 1px solid var(--border);
    padding-bottom: 0.75rem;
  }
  li span {
    font-size: 0.85rem;
  }
  code {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  button {
    border: 1px solid var(--border);
    border-radius: var(--radius-sm, 6px);
    padding: 0.3rem 0.5rem;
  }
</style>
