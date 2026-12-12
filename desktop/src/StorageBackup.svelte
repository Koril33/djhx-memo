<script module lang="ts">
  import { writable } from 'svelte/store';
  // The command and its outcome belong to this dataset process, not a dialog mount.
  type Report = {
    profiles: { profile_id: string; kind: string; schema_version: number }[];
    missing_count: string;
    missing_attachments: { profile_id: string; digest: string; reason: string }[];
    truncated: boolean;
    completeness: 'complete' | 'incomplete';
  };

  const busy = writable(false);
  const cancelRequested = writable(false);
  const report = writable<Report | null>(null);
  const error = writable<{ code: string; reading: boolean } | null>(null);
  const completed = writable('');
</script>

<script lang="ts">
  import { native } from './lib/bridge';

  export let language: 'zh-CN' | 'en';
  export let flush: () => Promise<void>;

  $: notice =
    $completed === 'backup'
      ? zh
        ? '备份已写入并核验。'
        : 'Backup saved and verified.'
      : $completed === 'restore'
        ? zh
          ? '已创建独立的恢复数据集。'
          : 'A separate dataset was restored.'
        : '';
  let encrypted = false;
  let preferences = false;
  let activate = false;
  let incomplete = false;
  let restorePreferences = false;
  $: zh = language === 'zh-CN';

  async function execute(action: 'backup' | 'verify' | 'restore') {
    if ($busy) return;
    const prepared = { encrypted, preferences, allow_incomplete: incomplete };
    const restoring = { restore: action === 'restore', activate, preferences: restorePreferences };
    $busy = true;
    $cancelRequested = false;
    $error = null;
    $completed = '';
    $report = null;
    try {
      if (action !== 'verify') await flush();
      const result =
        action === 'backup'
          ? await native<string | null>('write_dataset_backup', {
              options: prepared,
            })
          : await native<string | null>('check_dataset_backup', {
              options: restoring,
            });
      if (!result) return;
      if (action === 'verify') $report = JSON.parse(result);
      else $completed = action;
    } catch (failure) {
      const value = typeof failure === 'string' ? failure : '';
      $error = {
        code: /^STORAGE_[A-Z_]+$/.test(value) ? value : 'STORAGE_TARGET_UNAVAILABLE',
        reading: action !== 'backup',
      };
    } finally {
      $busy = false;
    }
  }
  async function cancel() {
    try {
      $cancelRequested = await native<boolean>('cancel_dataset_backup');
    } catch {
      $cancelRequested = false;
    }
  }
</script>

<section
  data-option="archive"
  data-fallback
  tabindex="-1"
  aria-label={zh ? '完整备份与恢复' : 'Full backups and restore'}
  aria-busy={$busy}
>
  <h3>{zh ? '完整备份' : 'Full backup'}</h3>
  <div class="settings-row">
    <div>
      {zh ? '笔记和附件' : 'Notes and attachments'}
      <small
        >{encrypted
          ? zh
            ? '使用口令加密。'
            : 'Encrypted with your passphrase.'
          : zh
            ? '普通归档包含可直接读取的笔记正文。'
            : 'A plain archive contains readable note contents.'}</small
      >
      {#if preferences}<small>{zh ? '包含可移植偏好。' : 'Includes portable preferences.'}</small
        >{/if}
      {#if incomplete}<small>{zh ? '允许缺失附件。' : 'Missing attachments allowed.'}</small>{/if}
    </div>
    <button class="secondary-button" disabled={$busy} on:click={() => execute('backup')}
      >{zh ? '创建备份…' : 'Create backup…'}</button
    >
  </div>
  <details>
    <summary>{zh ? '备份选项' : 'Backup options'}</summary>
    <label
      >{zh ? '使用口令加密' : 'Encrypt with a passphrase'}<input
        type="checkbox"
        role="switch"
        bind:checked={encrypted}
        disabled={$busy}
      /></label
    >
    <label
      >{zh ? '包含可移植偏好' : 'Include portable preferences'}<input
        type="checkbox"
        role="switch"
        bind:checked={preferences}
        disabled={$busy}
      /></label
    >
    <label
      >{zh ? '允许备份缺失附件的笔记' : 'Allow a backup with missing attachments'}<input
        type="checkbox"
        role="switch"
        bind:checked={incomplete}
        disabled={$busy}
      /></label
    >
  </details>
  <h3>{zh ? '验证与恢复' : 'Verify and restore'}</h3>
  <div class="settings-row">
    <div>
      {zh ? '检查归档' : 'Check archive'}
      <small
        >{zh
          ? '检查空间和附件的完整性，不恢复数据。'
          : 'Check workspaces and attachments without restoring data.'}</small
      >
    </div>
    <button class="secondary-button" disabled={$busy} on:click={() => execute('verify')}
      >{zh ? '验证备份…' : 'Verify backup…'}</button
    >
  </div>
  <div class="settings-row">
    <div>
      {zh ? '恢复到独立数据集' : 'Restore to a separate dataset'}
      <small
        >{activate
          ? zh
            ? '恢复后切换到新数据集。'
            : 'Switch to the restored dataset.'
          : zh
            ? '保留当前数据集，不自动切换。'
            : 'Keep the current dataset active.'}</small
      >
      {#if restorePreferences}<small
          >{zh ? '将应用归档中的偏好。' : 'Preferences from the archive will be applied.'}</small
        >{/if}
    </div>
    <button
      data-option="restore"
      class="secondary-button"
      disabled={$busy}
      on:click={() => execute('restore')}>{zh ? '从备份恢复…' : 'Restore from backup…'}</button
    >
  </div>
  <details>
    <summary>{zh ? '恢复选项' : 'Restore options'}</summary>
    <label
      >{zh ? '恢复完成后切换到新数据集' : 'Switch to the restored dataset'}<input
        type="checkbox"
        role="switch"
        bind:checked={activate}
        disabled={$busy}
      /></label
    >
    <label
      >{zh ? '应用归档中包含的偏好' : 'Apply preferences included in the archive'}<input
        type="checkbox"
        role="switch"
        bind:checked={restorePreferences}
        disabled={$busy}
      /></label
    >
  </details>
  {#if $busy}
    <p role="status">
      {$cancelRequested
        ? zh
          ? '正在等待取消完成…'
          : 'Waiting for cancellation…'
        : zh
          ? '正在处理备份操作…'
          : 'Working on the backup…'}
    </p>
    <button class="small-button" disabled={$cancelRequested} on:click={cancel}
      >{zh ? '取消操作' : 'Cancel operation'}</button
    >
  {/if}
  {#if $error}
    <p role="alert">
      {#if $error.reading && ['STORAGE_FORMAT_INVALID', 'STORAGE_CORRUPT_ARCHIVE'].includes($error.code)}
        {zh
          ? '无法读取备份，请检查文件是否完整、格式是否正确。'
          : 'Cannot read this backup. Check the file format and make sure the file is complete.'}
      {:else}
        {zh ? '备份操作未完成' : 'Backup operation incomplete'}
      {/if}
      · {$error.code}
    </p>
  {/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  {#if $report}
    <p role="status">
      {$report.completeness === 'complete'
        ? zh
          ? '归档完整'
          : 'Archive complete'
        : zh
          ? '归档有缺失'
          : 'Archive incomplete'}
      · {$report.profiles.length}
      {zh ? '个空间' : $report.profiles.length === 1 ? 'space' : 'spaces'}
      · {$report.missing_count}
      {zh
        ? '个缺失或损坏的附件'
        : $report.missing_count === '1'
          ? 'missing or corrupt attachment'
          : 'missing or corrupt attachments'}
    </p>
    <details>
      <summary>{zh ? '核验详情' : 'Verification details'}</summary>
      <ul>
        {#each $report.profiles as space (space.profile_id)}
          <li>{space.kind} · {space.profile_id} · SQLite {space.schema_version}</li>
        {/each}
        {#each $report.missing_attachments.slice(0, 50) as item (`${item.profile_id}:${item.digest}:${item.reason}`)}
          <li>{item.reason} · {item.profile_id} · {item.digest}</li>
        {/each}
      </ul>
      {#if $report.truncated || $report.missing_attachments.length > 50}
        <p>{zh ? '此处展示前 50 项附件问题。' : 'The first 50 attachment issues are shown.'}</p>
      {/if}
    </details>
  {/if}
</section>

<style>
  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 44px;
    gap: 12px;
    border-top: 1px solid var(--border);
  }
  details + h3 {
    padding-top: 20px;
  }
  summary {
    font-size: 13px;
  }
  .settings-row + .settings-row {
    border-top: 1px solid var(--border);
  }
</style>
