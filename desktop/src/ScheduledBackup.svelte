<script module lang="ts">
  import { writable } from 'svelte/store';
  interface Job {
    task_id: string;
    dataset_id: string;
    enabled: boolean;
    target: { kind: 'native'; path: string };
    interval_hours: number;
    retain_successful: number;
    capacity_bytes: string | null;
    encryption: 'none' | 'age_passphrase';
    last_success_at: string | null;
    next_due_at: string | null;
    last_error: string | null;
  }
  interface Status {
    dataset_id: string;
    jobs: Job[];
  }

  const working = writable(false);
  const failure = writable('');
  const status = writable<Status | undefined>(undefined);
  let statusRequest = 0;
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { confirmSettingsRemoval, native } from './lib/bridge';

  export let language: string;

  const MiB = 1024 * 1024;

  let editing = false;
  let mounted = false;
  let selected: Job | null = null;
  let enabled = false;
  let encrypted = false;
  let changeDirectory = false;
  let intervalHours = 24;
  let retainSuccessful = 7;
  let capacityMiB: number | undefined;

  $: zh = language === 'zh-CN';

  function start(job: Job | null): void {
    selected = job;
    enabled = job?.enabled ?? false;
    encrypted = job?.encryption === 'age_passphrase';
    changeDirectory = !job;
    intervalHours = job?.interval_hours ?? 24;
    retainSuccessful = job?.retain_successful ?? 7;
    capacityMiB = job?.capacity_bytes
      ? Number(BigInt(job.capacity_bytes) / BigInt(MiB))
      : undefined;
    editing = true;
    $failure = '';
  }

  function stamp(value: string | null): string {
    return value ? new Date(value).toLocaleString(language) : '—';
  }

  async function refresh(): Promise<void> {
    try {
      const ticket = ++statusRequest;
      const snapshot = JSON.parse(await native<string>('backup_schedule_status')) as Status;
      if (ticket === statusRequest) $status = snapshot;
    } catch (error) {
      if (!$status) $failure = String(error);
    }
  }

  async function save(): Promise<void> {
    if ($working) return;
    statusRequest++;
    $working = true;
    $failure = '';
    try {
      const saved = await native<boolean>('configure_backup_schedule', {
        options: {
          task_id: selected?.task_id ?? null,
          enabled,
          encrypted,
          pick_directory: changeDirectory,
          interval_hours: intervalHours,
          retain_successful: retainSuccessful,
          capacity_bytes: capacityMiB ? (BigInt(capacityMiB) * BigInt(MiB)).toString() : null,
        },
      });
      if (saved) {
        editing = false;
        await refresh();
      }
    } catch (error) {
      $failure = String(error);
    } finally {
      $working = false;
    }
  }

  async function remove(job: Job): Promise<void> {
    if ($working || !$status) return;
    const snapshot = $status;
    statusRequest++;
    $working = true;
    $failure = '';
    try {
      if (!(await confirmSettingsRemoval('backup_schedule'))) return;
      if (!mounted || $status !== snapshot || !snapshot.jobs.includes(job)) return;
      await native('delete_backup_schedule', { taskId: job.task_id });
      editing = false;
      await refresh();
    } catch (error) {
      $failure = String(error);
    } finally {
      $working = false;
    }
  }

  function errorMessage(code: string): string {
    if (code.includes('BUSY')) return zh ? '存储任务正在运行。' : 'A storage operation is running.';
    if (code.includes('SECRET'))
      return zh ? '请重新提供备份口令。' : 'Enter the backup passphrase again.';
    if (code.includes('PERMISSION') || code.includes('TARGET'))
      return zh
        ? '目标或系统凭据服务不可用。'
        : 'The destination or system credential service is unavailable.';
    if (code.includes('SPACE') || code.includes('LIMIT'))
      return zh
        ? '空间不足或达到了设定上限。'
        : 'Available space or a configured limit was reached.';
    if (code.includes('UNKNOWN'))
      return zh
        ? '上一次输出待核验，已暂停新备份。'
        : 'The previous output needs verification before new backups can start.';
    return zh ? '定期备份操作失败。' : 'The scheduled backup operation failed.';
  }

  onMount(() => {
    mounted = true;
    if (!$working) void refresh();
    const timer = setInterval(() => {
      if (!$working && !editing) void refresh();
    }, 5_000);
    return () => {
      mounted = false;
      clearInterval(timer);
    };
  });
</script>

<section
  class="backup-schedule"
  data-option="schedule"
  tabindex="-1"
  aria-busy={$working}
  aria-label={zh ? '定期备份' : 'Scheduled backups'}
>
  <h3>{zh ? '定期备份' : 'Scheduled backups'}</h3>
  <div class="settings-row">
    <div>
      {zh ? '备份计划' : 'Backup schedule'}
      <small
        >{zh
          ? '应用运行时检查是否到期。当前版本保留所有已验证归档。'
          : 'The app checks the schedule while running. All verified archives are retained.'}</small
      >
    </div>
    {#if !editing}
      <button class="secondary-button" disabled={$working || !$status} on:click={() => start(null)}>
        {zh ? '添加备份计划' : 'Add schedule'}
      </button>
    {/if}
  </div>
  {#if $failure}<p class="inline-error" role="alert">{errorMessage($failure)}</p>{/if}
  {#each $status?.jobs ?? [] as job (job.task_id)}
    <div class="schedule-row">
      <strong>{job.target.path}</strong>
      <span>
        {job.dataset_id !== $status?.dataset_id
          ? zh
            ? '等待激活此数据集'
            : 'Waiting for this dataset'
          : job.enabled
            ? zh
              ? '已启用'
              : 'Enabled'
            : zh
              ? '已关闭'
              : 'Disabled'}
      </span>
      <span>{zh ? '上次成功' : 'Last success'} · {stamp(job.last_success_at)}</span>
      <span>{zh ? '下次到期' : 'Next due'} · {stamp(job.next_due_at)}</span>
      {#if job.last_error}<p class="inline-error">{errorMessage(job.last_error)}</p>{/if}
      <div class="schedule-actions">
        {#if job.dataset_id === $status?.dataset_id}
          <button class="secondary-button" disabled={$working} on:click={() => start(job)}>
            {zh ? '修改计划' : 'Edit schedule'}
          </button>
        {/if}
        <button class="secondary-button" disabled={$working} on:click={() => void remove(job)}>
          {zh ? '移除计划' : 'Remove schedule'}
        </button>
      </div>
    </div>
  {/each}
  {#if editing}
    <form on:submit|preventDefault={() => void save()}>
      <label
        ><input type="checkbox" bind:checked={enabled} />{zh
          ? '启用定期备份'
          : 'Enable this schedule'}</label
      >
      <label
        ><input type="checkbox" bind:checked={encrypted} />{zh
          ? '使用 age 口令加密'
          : 'Encrypt with an age passphrase'}</label
      >
      {#if selected}
        <label
          ><input type="checkbox" bind:checked={changeDirectory} />{zh
            ? '重新选择目标目录'
            : 'Choose another destination folder'}</label
        >
      {/if}
      <label>
        {zh ? '间隔（小时）' : 'Interval (hours)'}
        <input type="number" min="1" max="720" step="1" bind:value={intervalHours} required />
      </label>
      <label>
        {zh ? '保留份数（供轮换计划使用）' : 'Retention count for future rotation'}
        <input type="number" min="1" max="365" step="1" bind:value={retainSuccessful} required />
      </label>
      <label>
        {zh ? '容量上限（MiB，可选）' : 'Capacity limit (MiB, optional)'}
        <input type="number" min="1" max="67108864" step="1" bind:value={capacityMiB} />
      </label>
      <div class="schedule-actions">
        <button type="submit" class="primary-button" disabled={$working}>
          {changeDirectory
            ? zh
              ? '选择目录并保存'
              : 'Choose folder and save'
            : zh
              ? '保存计划'
              : 'Save schedule'}
        </button>
        <button
          type="button"
          class="secondary-button"
          disabled={$working}
          on:click={() => (editing = false)}
        >
          {zh ? '取消编辑' : 'Cancel'}
        </button>
      </div>
    </form>
  {/if}
</section>

<style>
  .backup-schedule,
  .schedule-row,
  form {
    display: grid;
    gap: 8px;
  }
  .schedule-row {
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px;
    overflow-wrap: anywhere;
  }
  form label,
  .schedule-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  input[type='number'] {
    width: 8em;
  }
</style>
