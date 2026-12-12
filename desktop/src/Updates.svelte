<script lang="ts">
  import Icon from './Icon.svelte';
  import { brandNames } from './lib/brand';
  import {
    updateStatus,
    updateFeedback,
    installingUpdate,
    savedPackage,
    phaseNames as names,
    updateErrors as errors,
    updateMode,
    policyChange,
    action,
    exportPackage,
    readyForInstall,
  } from './lib/update-state';
  import {
    policyChangePending,
    updateCommandPending,
    sourceChangePending,
  } from './lib/update-commands';
  import { formatTime, type Preferences } from './lib/preferences';
  export let language: 'zh-CN' | 'en';
  export let timeZone: Preferences['timeZone'];
  export let install: () => Promise<void>;
  $: status = $updateStatus;
  $: installing = $installingUpdate;
  $: installError = $updateFeedback;
  $: packageSaved = $savedPackage;
  $: mode = status ? updateMode(status) : 'manual';
  $: policyDisabled =
    installing ||
    $sourceChangePending ||
    $policyChangePending ||
    ($updateCommandPending && status?.phase !== 'downloading') ||
    !!status?.source_changing;
  const networks: Record<string, [string, string]> = {
    unmetered: ['非计费网络', 'Unmetered network'],
    estimated: ['非计费网络（系统估计）', 'Unmetered (system estimate)'],
    metered: ['计费网络', 'Metered network'],
    offline: ['已离线', 'Offline'],
    unknown: ['无法判断网络是否计费', 'Network cost unknown'],
  };
  const waiting: Record<string, [string, string]> = {
    metered: [
      '等待非计费网络，可手动下载一次。',
      'Waiting for an unmetered network. You can download once now.',
    ],
    offline: ['等待联网', 'Waiting for a network connection'],
    unknown: [
      '无法判断是否计费，已暂停自动下载。',
      'Automatic download paused. Network cost unknown.',
    ],
    notify: ['仅提醒，需手动下载。', 'Notify only. Download manually to continue.'],
    manual: ['如需下载，请手动确认。', 'Start the download manually.'],
    deferred: ['已选择稍后，此版本不会再次提醒。', 'Deferred. Reminders for this version are off.'],
    canceled: ['已取消本次下载。', 'Download canceled.'],
    disabled: ['已关闭自动检查。', 'Automatic checks are off.'],
    inactive: ['等待应用回到前台。', 'Waiting for the app to return to the foreground.'],
    busy: ['等待其他任务结束。', 'Waiting for another task to finish.'],
    unsupported: ['此渠道不支持自动下载。', 'Automatic downloads are unavailable on this channel.'],
    storage: ['请检查可用空间和写入权限。', 'Check available space and write access.'],
    source: ['请检查当前下载源。', 'Check the download source.'],
    interrupted: [
      '下载中断，条件恢复后将再次尝试。',
      'Download interrupted. Will retry when possible.',
    ],
    verification: [
      '安装包校验未通过，请检查来源。',
      'Package could not be verified. Check the download source.',
    ],
    retry: ['稍后自动重试。', 'Will retry automatically.'],
  };
  let mirrorOpen = false;

  let mirrorBase = '';
  $: commandPending = $updateCommandPending;
  $: external = status?.target === 'system-managed';
  $: managed = external || status?.target === 'linux-browser-deb';
  $: downloadable = !!status?.can_download;
  $: errorCode = installError || (status?.error !== 'UPDATE_CANCELED' ? status?.error : '');
  $: phase = status?.phase ?? 'idle';
  $: zh = language === 'zh-CN';
  $: busy =
    installing ||
    $policyChangePending ||
    $sourceChangePending ||
    !!status?.source_changing ||
    !!status?.operation_pending ||
    commandPending ||
    ['checking', 'downloading', 'preparing'].includes(status?.phase ?? '');
  function label(pair: [string, string] | undefined) {
    return pair?.[zh ? 0 : 1] ?? (zh ? '更新未完成，请重试。' : 'Update failed. Try again.');
  }
  function primaryAction() {
    if (phase === 'ready') return install();
    return action(downloadable ? 'download' : 'check');
  }
  async function changeSource(source: string, customBaseUrl?: string) {
    if (await action('source', { downloadSource: source, customBaseUrl })) mirrorOpen = false;
  }
</script>

<section class="updates-page" aria-label={zh ? '软件更新' : 'Software updates'}>
  <div class="update-overview" data-option="update" tabindex="-1">
    <span class="update-symbol"><Icon name="download" size={24} /></span>
    <div class="update-identity">
      <h3>{brandNames[language]} <span>v{status?.current_version ?? '—'}</span></h3>
      <p>
        {external
          ? zh
            ? '外部管理渠道'
            : 'Externally managed'
          : managed
            ? zh
              ? 'Linux · 系统软件包管理'
              : 'Linux · System packages'
            : status?.target === 'linux-x86_64-deb'
              ? 'Linux DEB'
              : status?.target === 'windows-x86_64-nsis'
                ? zh
                  ? 'Windows · 稳定版'
                  : 'Windows · Stable'
                : '—'}
      </p>
    </div>
    <span
      class="update-state"
      class:current={phase === 'up_to_date' || phase === 'completed'}
      aria-live="polite"
      >{managed
        ? zh
          ? '手动更新'
          : 'Manual updates'
        : label(names[installing ? 'preparing' : phase])}</span
    >
  </div>
  {#if status?.last_checked && !managed}<p class="update-last">
      {zh ? '上次检查' : 'Last checked'} · {formatTime(
        new Date(status.last_checked * 1000).toISOString(),
        language,
        timeZone,
        '',
      )}
    </p>{/if}
  {#if external}
    <div
      class="update-card"
      data-option="policy"
      data-fallback
      tabindex="-1"
      data-channel="system-managed"
    >
      <p>
        {zh
          ? '此安装渠道不支持应用内检查、下载或安装更新。请通过原安装渠道获取新版本。'
          : 'Checking, downloading and installing updates are unavailable for this build. Use your original installation channel.'}
      </p>
      {#if status?.manual_download_supported === false}<p>
          {zh ? '此架构没有可用的 DEB。' : 'No DEB is available for this architecture.'}
        </p>{/if}
      <button class="text-button" on:click={() => action('release_page')}
        >{zh ? '在 GitHub 查看发行版本' : 'View releases on GitHub'}</button
      >
    </div>
  {:else if managed}
    <div class="update-card" data-fallback tabindex="-1">
      <h4>{zh ? '通过 DEB 安装包更新' : 'Update with the DEB package'}</h4>
      {#if status?.browser_mirror_supported && status.download_source === 'custom'}
        <button class="text-button" disabled={busy} on:click={() => action('check')}>
          {zh ? '核验发行目录以获取镜像地址' : 'Verify catalog to locate the mirror package'}
        </button>
        {#if status.browser_release_version}<p>v{status.browser_release_version}</p>{/if}
      {/if}
      <p class="update-muted">
        {zh
          ? '在浏览器下载 DEB 后，通过系统包管理器安装。'
          : 'Download the DEB in your browser and install it with your package manager.'}
      </p>
      {#if status?.manual_download_supported === false}<p class="update-muted">
          {zh
            ? '此架构暂无 DEB，请查看下载页。'
            : 'No DEB is available for this architecture. Visit the download page.'}
        </p>{/if}
      <button
        class="primary-button"
        on:click={() => action('download_page')}
        disabled={!!status && !status.selected_package_url}
        >{zh ? '下载最新 DEB（在浏览器中打开）' : 'Download latest DEB (opens browser)'}</button
      >
      {#if errorCode}<p class="update-error" role="alert">{label(errors[errorCode])}</p>{/if}
    </div>
  {:else}
    <div class="update-card">
      {#if status?.candidate}<div class="release-heading">
          <h4>
            {zh ? '可用版本' : 'Available version'} <strong>v{status.candidate.version}</strong>
          </h4>
          <span>{(status.candidate.size / 1048576).toFixed(1)} MiB</span>
        </div>
        {#if phase === 'ready' && status?.downloaded_from}<p class="update-muted">
            {zh
              ? '本包下载来源：'
              : 'This package was downloaded from: '}{status.downloaded_from === 'memo'
              ? 'memo.djhx.site'
              : status.downloaded_from === 'github'
                ? 'GitHub'
                : (status.observed_package_url ?? (zh ? '自定义镜像' : 'Custom mirror'))}
          </p>{/if}
        <p class="release-notes">{status.candidate.notes}</p>
      {:else}<h4>
          {phase === 'up_to_date'
            ? zh
              ? '你正在使用最新版本'
              : 'You’re up to date'
            : zh
              ? '保持更新'
              : 'Keep up to date'}
        </h4>{/if}
      {#if status?.cache_pending}
        <p class="update-muted">
          {zh ? '安装包待核验，请联网检查。' : 'Package awaiting verification. Check when online.'}
        </p>
      {/if}
      {#if status?.wait_reason && !status.cache_pending && waiting[status.wait_reason]}
        <p class="update-muted" role="status">{label(waiting[status.wait_reason])}</p>
      {/if}
      {#if phase === 'downloading' && status?.candidate}<div class="update-progress">
          <progress max={status.candidate.size} value={status.downloaded}></progress><span
            >{(status.downloaded / 1048576).toFixed(1)} / {(
              status.candidate.size / 1048576
            ).toFixed(1)} MiB</span
          >
        </div>{/if}
      {#if errorCode}<div class="update-error" role="alert">
          <Icon name="circle-alert" size={18} /><span>{label(errors[errorCode])}</span>
        </div>{/if}
      {#if status?.target === 'linux-x86_64-deb'}
        <p class="update-muted">
          {zh
            ? '稳定渠道 · 系统将请求管理员授权，APT 会安装此 DEB 及必要依赖。'
            : 'Stable channel · The system will request administrator authorization to install this DEB and its required dependencies.'}
        </p>
      {/if}
      <div class="update-actions">
        {#if phase !== 'downloading'}<button
            class="primary-button"
            data-action={phase === 'ready'
              ? 'install-update'
              : downloadable
                ? 'download-update'
                : 'check-update'}
            disabled={busy || !status?.target || (phase === 'ready' && !readyForInstall(status))}
            on:click={primaryAction}
            ><Icon
              name={downloadable ? 'download' : phase === 'ready' ? 'rotate-ccw' : 'refresh-cw'}
              size={17}
            />{phase === 'ready'
              ? zh
                ? '重启并更新'
                : 'Restart and update'
              : downloadable
                ? zh
                  ? '下载更新'
                  : 'Download update'
                : zh
                  ? '检查更新'
                  : 'Check for updates'}</button
          >
        {:else}<button class="secondary-button" on:click={() => action('cancel')}
            >{zh ? '取消下载' : 'Cancel download'}</button
          >{/if}
        {#if downloadable || phase === 'ready'}
          <button
            class="text-button"
            data-action="check-update"
            disabled={busy}
            on:click={() => action('check')}>{zh ? '检查更新' : 'Check for updates'}</button
          >
        {/if}
        {#if status?.candidate && !busy}<button class="text-button" on:click={() => action('defer')}
            >{zh ? '稍后' : 'Later'}</button
          >{/if}
      </div>
    </div>
    {#if status}
      <div class="update-card update-preferences">
        <h4>{zh ? '更新方式' : 'Update preferences'}</h4>
        <label class="update-preference">
          <span>{zh ? '检查与下载' : 'Check and download'}</span>
          <select
            data-option="policy"
            value={mode}
            disabled={policyDisabled}
            on:change={(event) => {
              const next = event.currentTarget.value;
              event.currentTarget.value = mode;
              void action(
                'preferences',
                policyChange(next, status?.download_policy ?? 'unmetered'),
              );
            }}
          >
            <option value="auto">{zh ? '自动下载' : 'Automatic download'}</option>
            <option value="notify">{zh ? '仅提醒' : 'Notify only'}</option>
            <option value="manual">{zh ? '手动检查' : 'Manual checks'}</option>
          </select>
        </label>
        {#if $policyChangePending}<p role="status">
            {zh
              ? '正在等待更新任务结束并保存偏好…'
              : 'Waiting for the update task and saving preferences…'}
          </p>{/if}
        <div data-option="metered" tabindex="-1">
          {#if mode === 'auto'}
            <label class="update-preference">
              <span>{zh ? '允许计费网络' : 'Allow metered networks'}</span>
              <input
                type="checkbox"
                role="switch"
                checked={status.download_policy === 'any'}
                disabled={policyDisabled}
                on:change={(event) => {
                  const allow = event.currentTarget.checked;
                  event.currentTarget.checked = !allow;
                  void action('preferences', {
                    autoCheck: true,
                    downloadPolicy: allow ? 'any' : 'unmetered',
                  });
                }}
              />
            </label>
            <p class="update-muted">
              {zh
                ? '开启后也会在计费或费用未知的网络上下载，可能产生流量费用。'
                : 'When enabled, downloads on metered or unknown networks may incur data charges.'}
            </p>
          {:else}
            <p class="update-muted">
              {zh
                ? '选择自动下载后可设置计费网络。'
                : 'Choose automatic download to set metered network preferences.'}
            </p>
          {/if}
          <p>
            {zh ? '当前网络' : 'Current network'} · {label(
              networks[status.network ?? 'unknown'] ?? networks.unknown,
            )}
          </p>
        </div>
      </div>
    {/if}
  {/if}
  {#if !external}
    <div class="update-card" data-option="source" tabindex="-1">
      <label class="update-preference"
        ><span>{zh ? '下载源' : 'Download source'}</span><select
          value={status?.download_source ?? 'memo'}
          disabled={!status ||
            installing ||
            phase === 'preparing' ||
            $sourceChangePending ||
            $policyChangePending ||
            !!status.source_changing ||
            (busy && phase !== 'downloading')}
          on:change={(event) => {
            const source = event.currentTarget.value;
            event.currentTarget.value = status?.download_source ?? 'memo';
            void changeSource(source);
          }}
        >
          <option value="memo">memo.djhx.site</option><option value="github">GitHub</option>
          {#if status?.download_source === 'custom'}
            <option value="custom" disabled>{zh ? '自定义镜像' : 'Custom mirror'}</option>
          {/if}
        </select></label
      >
      <p class="update-muted">
        {$sourceChangePending || status?.source_changing
          ? zh
            ? '正在停止下载并切换来源…'
            : 'Stopping the transfer and changing source…'
          : zh
            ? '下载失败时可切换来源重试。'
            : 'Switch source and retry if a download fails.'}
      </p>
      {#if !managed || status?.browser_mirror_supported}
        {#if mirrorOpen}
          <form on:submit|preventDefault={() => changeSource('custom', mirrorBase.trim())}>
            <label class="update-preference">
              <span>{zh ? 'HTTPS 镜像基址' : 'HTTPS mirror base URL'}</span>
              <input
                type="url"
                maxlength="2048"
                placeholder="https://mirror.example/releases/"
                bind:value={mirrorBase}
                required
              />
            </label>
            <button class="text-button" type="submit" disabled={busy && phase !== 'downloading'}
              >{zh ? '保存镜像' : 'Save mirror'}</button
            >
            <button class="text-button" type="button" on:click={() => (mirrorOpen = false)}
              >{zh ? '收起' : 'Close'}</button
            >
          </form>
        {:else}
          <button
            class="text-button"
            disabled={!status || (busy && phase !== 'downloading')}
            on:click={() => {
              mirrorBase = status?.custom_base_url ?? '';
              mirrorOpen = true;
            }}>{zh ? '设置 HTTPS 下载镜像' : 'Set HTTPS download mirror'}</button
          >
        {/if}
      {/if}
      {#if status?.source_error}<p class="update-error" role="alert">
          {label(errors[status.source_error])}
        </p>{/if}
      {#if status?.target === 'linux-x86_64-deb'}
        <button class="text-button" on:click={() => action('download_page')}
          >{zh ? '在浏览器打开下载页' : 'Open download in browser'}</button
        >
      {/if}
      <button class="text-button" on:click={() => action('release_page')}
        >{zh ? '在 GitHub 查看发行版本' : 'View releases on GitHub'}</button
      >
    </div>
  {/if}
  {#if status && !external}
    <details class="update-card update-locations" data-option="details">
      <summary>{zh ? '签名、安装包与缓存' : 'Signature, package & cache'}</summary>
      <p>{zh ? '签名目录' : 'Signed catalog'} · {status.catalog_url ?? '—'}</p>
      <p class="update-muted">
        {status.catalog_verified
          ? zh
            ? '目录已核验'
            : 'Catalog verified'
          : zh
            ? '目录尚未核验'
            : 'Catalog not verified'}
      </p>
      <p>{zh ? '所选包地址' : 'Selected package URL'} · {status.selected_package_url ?? '—'}</p>
      {#if status.observed_package_url}<p>
          {zh ? '实际下载地址' : 'Observed download URL'} · {status.observed_package_url}
        </p>{/if}
      {#if !managed}
        {#if status.package_verified}
          <button class="text-button" disabled={busy} on:click={exportPackage}>
            {zh ? '另存已核验安装包…' : 'Save verified package as…'}
          </button>
          {#if packageSaved}<p role="status">{zh ? '已另存安装包。' : 'Package saved.'}</p>{/if}
        {/if}
        <p>{zh ? '更新缓存' : 'Update cache'} · {status.cache_location ?? '—'}</p>
        <button class="text-button" disabled={busy} on:click={() => action('clear_cache')}>
          {zh ? '清理安装包缓存' : 'Clear package cache'}
        </button>
        <p class="update-muted">
          {status.package_verified
            ? zh
              ? '安装包已核验'
              : 'Package verified'
            : zh
              ? '安装包尚未核验'
              : 'Package not verified'}
        </p>
      {/if}
    </details>
  {/if}
</section>

<style>
  .updates-page > * {
    min-width: 0;
  }
  .update-locations {
    overflow-wrap: anywhere;
  }
  .updates-page {
    display: grid;
    gap: 16px;
  }
  .update-overview {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 4px 0;
    flex-wrap: wrap;
  }
  .update-symbol {
    display: grid;
    place-items: center;
    width: 48px;
    height: 48px;
    border-radius: 14px;
    background: var(--selected);
    color: var(--accent);
    flex: none;
  }
  .update-identity {
    flex: 1;
    min-width: 180px;
  }
  .update-identity h3 {
    margin: 0;
    font-size: 17px;
  }
  .update-identity h3 span {
    font-size: 13px;
    color: var(--muted);
    font-weight: 400;
    margin-left: 6px;
  }
  .update-identity p,
  .update-last {
    margin: 5px 0 0;
    color: var(--muted);
    font-size: 12px;
  }
  .update-state {
    font-size: 12px;
    color: var(--muted);
    background: var(--hover);
    padding: 6px 10px;
    border-radius: 20px;
  }
  .update-state.current {
    background: var(--selected);
    color: var(--accent);
  }
  .update-card {
    padding: 16px 0 0;
    border-top: 1px solid var(--border);
  }
  h4 {
    font-size: 14px;
    margin: 0;
    font-weight: 600;
  }
  .release-heading {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .release-heading strong {
    color: var(--accent);
    margin-left: 6px;
  }
  .release-heading > span,
  .update-muted {
    color: var(--muted);
    font-size: 12px;
  }
  .release-notes {
    white-space: pre-wrap;
    font-size: 13px;
    line-height: 1.75;
    margin: 14px 0 0;
    max-height: 192px;
    overflow: auto;
  }
  .update-error {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    padding: 12px;
    background: var(--error-surface);
    color: var(--danger);
    border-radius: 9px;
    margin-top: 16px;
    font-size: 13px;
  }
  .update-error :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .update-actions {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-top: 20px;
  }
  .update-actions button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 38px;
  }
  .update-preferences h4 {
    margin-bottom: 8px;
  }
  .update-preference {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    min-height: 52px;
    font-size: 13px;
  }
  .update-preference + [data-option='metered'] {
    border-top: 1px solid var(--border);
  }
  select {
    max-width: 100%;
    padding: 0 8px;
    color: var(--ink);
    background: var(--canvas);
    border: 1px solid var(--border);
    border-radius: 8px;
    font: inherit;
  }
  input[role='switch'] {
    accent-color: var(--accent);
    width: 18px;
    height: 18px;
  }
  .update-progress {
    margin-top: 18px;
    display: grid;
    gap: 8px;
  }
  progress {
    width: 100%;
    height: 6px;
    accent-color: var(--accent);
  }
  .update-progress span {
    color: var(--muted);
    font-size: 12px;
    text-align: right;
  }
  @media (max-width: 500px) {
    .update-card {
      padding: 16px;
    }
    .update-overview {
      gap: 10px;
    }
  }
</style>
