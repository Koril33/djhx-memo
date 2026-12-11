<script lang="ts">
  import { native } from './lib/bridge';

  export let language: 'zh-CN' | 'en';
  export let flush: () => Promise<void>;

  type Report = {
    profiles: { profile_id: string; kind: string; schema_version: number }[];
    missing_count: string;
    missing_attachments: { profile_id: string; digest: string; reason: string }[];
    truncated: boolean;
    completeness: 'complete' | 'incomplete';
  };
  let busy = false;
  let cancelRequested = false;
  let error = '';
  let notice = '';
  let report: Report | null = null;
  let encrypted = false;
  let preferences = false;
  let activate = false;
  let incomplete = false;
  let restorePreferences = false;
  $: zh = language === 'zh-CN';

  async function execute(action: 'backup' | 'verify' | 'restore') {
    if (busy) return;
    busy = true;
    cancelRequested = false;
    error = '';
    notice = '';
    report = null;
    try {
      if (action !== 'verify') await flush();
      const result =
        action === 'backup'
          ? await native<string | null>('write_dataset_backup', {
              options: { encrypted, preferences, allow_incomplete: incomplete },
            })
          : await native<string | null>('check_dataset_backup', {
              options: { restore: action === 'restore', activate, preferences: restorePreferences },
            });
      if (!result) return;
      if (action === 'verify') report = JSON.parse(result);
      else if (action === 'backup')
        notice = zh ? '备份已写入并核验。' : 'Backup saved and verified.';
      else notice = zh ? '已创建独立的恢复数据集。' : 'A separate dataset was restored.';
    } catch (failure) {
      const value = typeof failure === 'string' ? failure : '';
      error = /^STORAGE_[A-Z_]+$/.test(value) ? value : 'STORAGE_TARGET_UNAVAILABLE';
    } finally {
      busy = false;
    }
  }
  async function cancel() {
    try {
      cancelRequested = await native<boolean>('cancel_dataset_backup');
    } catch {
      cancelRequested = false;
    }
  }
</script>

<section aria-label={zh ? '完整备份与恢复' : 'Full backups and restore'} aria-busy={busy}>
  <h3>{zh ? '完整备份与恢复' : 'Full backups and restore'}</h3>
  <label
    ><input type="checkbox" bind:checked={encrypted} disabled={busy} />
    {zh ? '使用口令加密' : 'Encrypt with a passphrase'}</label
  >
  <label
    ><input type="checkbox" bind:checked={preferences} disabled={busy} />
    {zh ? '包含可移植偏好' : 'Include portable preferences'}</label
  >
  {#if !encrypted}<p>
      {zh
        ? '普通归档包含可直接读取的笔记正文。'
        : 'A plain archive contains readable note contents.'}
    </p>{/if}
  <label
    ><input type="checkbox" bind:checked={incomplete} disabled={busy} />
    {zh ? '允许备份缺失附件的笔记' : 'Allow a backup with missing attachments'}</label
  >
  <button class="small-button" disabled={busy} on:click={() => execute('backup')}
    >{zh ? '创建备份…' : 'Create backup…'}</button
  >
  <label
    ><input type="checkbox" bind:checked={activate} disabled={busy} />
    {zh ? '恢复完成后切换到新数据集' : 'Switch to the restored dataset'}</label
  >
  <label
    ><input type="checkbox" bind:checked={restorePreferences} disabled={busy} />
    {zh ? '应用归档中包含的偏好' : 'Apply preferences included in the archive'}</label
  >
  <div>
    <button class="small-button" disabled={busy} on:click={() => execute('verify')}
      >{zh ? '验证备份…' : 'Verify backup…'}</button
    >
    <button class="small-button" disabled={busy} on:click={() => execute('restore')}
      >{zh ? '从备份恢复…' : 'Restore from backup…'}</button
    >
  </div>
  {#if busy}
    <p role="status">
      {cancelRequested
        ? zh
          ? '正在等待取消完成…'
          : 'Waiting for cancellation…'
        : zh
          ? '正在处理备份操作…'
          : 'Working on the backup…'}
    </p>
    <button class="small-button" disabled={cancelRequested} on:click={cancel}
      >{zh ? '取消操作' : 'Cancel operation'}</button
    >
  {/if}
  {#if error}
    <p role="alert">
      {zh ? '备份操作未完成' : 'Backup operation incomplete'} · {error}
    </p>
  {/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  {#if report}
    <p role="status">
      {report.completeness === 'complete'
        ? zh
          ? '归档完整'
          : 'Archive complete'
        : zh
          ? '归档有缺失'
          : 'Archive incomplete'}
      · {report.profiles.length}
      {zh ? '个空间' : 'spaces'}
      · {report.missing_count}
      {zh ? '个缺失或损坏的附件' : 'missing or corrupt attachments'}
    </p>
    <details>
      <summary>{zh ? '核验详情' : 'Verification details'}</summary>
      <ul>
        {#each report.profiles as space (space.profile_id)}
          <li>{space.kind} · {space.profile_id} · SQLite {space.schema_version}</li>
        {/each}
        {#each report.missing_attachments.slice(0, 50) as item (`${item.profile_id}:${item.digest}:${item.reason}`)}
          <li>{item.reason} · {item.profile_id} · {item.digest}</li>
        {/each}
      </ul>
      {#if report.truncated || report.missing_attachments.length > 50}
        <p>{zh ? '此处展示前 50 项附件问题。' : 'The first 50 attachment issues are shown.'}</p>
      {/if}
    </details>
  {/if}
</section>

<style>
  section {
    display: grid;
    justify-items: start;
    gap: 0.5rem;
  }
  label,
  p {
    margin: 0;
  }
</style>
