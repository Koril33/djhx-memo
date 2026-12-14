<script module lang="ts">
  // The modal can unmount while a write is in flight. A fresh instance must
  // not read and expose the old link before that session's write settles.
  const shareWrites = new WeakMap<import("./api").Session, Promise<unknown>>();
</script>

<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import Icon from "../../desktop/src/Icon.svelte";
  import { createTranslator, type Language } from "../../desktop/src/lib/i18n";
  import {
    formatTime,
    type Preferences,
  } from "../../desktop/src/lib/preferences";
  import {
    attachmentLimits,
    getShare,
    listDevices,
    listShares,
    manageShare as writeShare,
    revokeDevice,
    forgetDevice,
    ApiError,
    type Session,
  } from "./api";

  type Tab = "account" | "devices" | "appearance" | "editor" | "share";
  type Device = Awaited<ReturnType<typeof listDevices>>[number];
  type Limits = Awaited<ReturnType<typeof attachmentLimits>>;
  type Share = Awaited<ReturnType<typeof getShare>>;

  export let session: Session;
  export let language: Language;
  export let preferences: Preferences;
  export let tab: Tab = "account";
  export let allowShare = false;
  export let manageShare = false;
  export let allowImages = false;
  export let noteId: string | null = null;
  export let noteTitle = "";
  export let noteTitles: ReadonlyMap<string, string>;
  export let shareAnchor: { id: string; rev: string } | null = null;
  export let onOpenShareNote: (noteId: string) => void;
  export let onClose: () => void;
  export let onLogout: () => void;
  export let onSessionLost: () => void;
  export let onError: (error: unknown) => string;
  export let onPreference: <K extends keyof Preferences>(
    key: K,
    value: Preferences[K],
  ) => void;

  let deviceOwner = session.session_tag;
  $: if (deviceOwner !== session.session_tag) {
    generation++;
    devices = undefined;
    failure = "";
    busy = false;
    deviceOwner = session.session_tag;
    if (dialog?.open) void load();
  }
  let dialog: HTMLDialogElement;
  let alive = true;
  let devices: Device[] | undefined;
  let quota: Limits | undefined;
  let shares: Share[] | undefined;
  let busy = false;
  let failure = "";
  let notice = "";
  let expiration = 604800;
  let generation = 0;
  let unknown = new Set<string>();
  // A successful revocation can report a newer note revision. It does not
  // constitute the user's approval to share that revision.
  $: anchorMismatch = !!noteId && !!shares && (
    shareAnchor?.id !== noteId ||
    shares[0]?.note_id !== noteId ||
    shares[0]?.note_rev !== shareAnchor.rev
  );
  $: t = createTranslator(language);

  function words(zh: string, en: string): string {
    return language === "zh-CN" ? zh : en;
  }

  function time(value: string | null): string {
    return formatTime(value, language, preferences.timeZone, t("noRecord"));
  }

  function humanBytes(bytes: number): string {
    return `${new Intl.NumberFormat(language, { maximumFractionDigits: 2 }).format(bytes / (1024 * 1024))} MiB`;
  }

  async function load(): Promise<void> {
    const call = ++generation;
    const owner = session.session_tag;
    const current = tab;
    failure = "";
    busy = true;
    try {
      if (current === "devices") {
        const next = await listDevices();
        if (alive && call === generation && owner === session.session_tag)
          devices = next;
      } else if (current === "share" && manageShare) {
        const pending = shareWrites.get(session);
        if (pending) {
          await pending.catch(() => {});
          if (!alive || call !== generation || owner !== session.session_tag) return;
        }
        const next = noteId
          ? [await getShare(noteId, session.epoch)]
          : await listShares(session.epoch);
        if (alive && call === generation && owner === session.session_tag) {
          shares = next;
          unknown = new Set();
        }
      } else if (current === "account" && allowImages) {
        const next = await attachmentLimits(session.epoch);
        if (alive && call === generation && owner === session.session_tag)
          quota = next;
      }
    } catch (error) {
      if (alive && call === generation && owner === session.session_tag)
        failure = onError(error);
    } finally {
      if (alive && call === generation && owner === session.session_tag)
        busy = false;
    }
  }

  function select(next: Tab): void {
    tab = next;
    notice = "";
    void load();
  }

  async function forget(device: Device): Promise<void> {
    if (
      busy ||
      !device.can_remove ||
      !device.revoked_at ||
      !confirm(t("forgetDeviceConfirm"))
    )
      return;
    const tag = session.session_tag;
    const call = ++generation;
    const current = () =>
      alive && call === generation && tag === session.session_tag;
    busy = true;
    failure = "";
    try {
      await forgetDevice(device.id);
      if (!current()) return;
      devices = devices?.filter((row) => row.id !== device.id);
      notice = t("forgetDeviceDone");
      await load();
    } catch (error) {
      if (current()) {
        failure =
          error instanceof ApiError && error.code === "DEVICE_NOT_REVOKED"
            ? t("deviceNotRevoked")
            : onError(error);
        busy = false;
        if (error instanceof ApiError && error.code === "DEVICE_NOT_REVOKED") {
          const message = failure;
          const refreshed = generation + 1;
          await load();
          if (alive && generation === refreshed && tag === session.session_tag)
            failure = message;
        }
      }
    } finally {
      if (current()) busy = false;
    }
  }

  async function revoke(device: Device): Promise<void> {
    if (
      !confirm(
        words(
          "确认吊销此设备？设备需重新登录。",
          "Revoke this device? It will need to sign in again.",
        ),
      )
    )
      return;
    busy = true;
    failure = "";
    const call = ++generation;
    try {
      await revokeDevice(device.id);
      if (!alive) return;
      if (device.id === session.device_id) return onSessionLost();
      if (call === generation) await load();
    } catch (error) {
      if (alive && call === generation) failure = onError(error);
    } finally {
      if (alive && call === generation) busy = false;
    }
  }

  async function share(
    row: Share,
    action: "create" | "rotate" | "revoke",
  ): Promise<void> {
    if (action !== "revoke" && !noteId) {
      // Creating a link grants current-and-future image access; confirm the
      // actual note and revision before issuing it.
      onOpenShareNote(row.note_id);
      return;
    }
    if (busy || unknown.has(row.note_id) || shareWrites.has(session)) return;
    if (
      action !== "revoke" &&
      (shareAnchor?.id !== row.note_id || shareAnchor.rev !== row.note_rev)
    ) {
      failure = words(
        "笔记已在其他设备更新，请返回查看后再分享。",
        "This note changed on another device. Review it before sharing.",
      );
      return;
    }
    const message =
      action === "revoke"
        ? words(
            "停止分享后，现有链接与配图将无法访问。",
            "The existing share link and its images will stop working.",
          )
        : action === "rotate"
          ? words(
              "生成新链接后，旧链接与配图将无法访问。后续同步的正文与图片同样对持链接者可见。",
              "The old link and its images will stop working after rotation. Content and images synced later are also visible to link holders.",
            )
          : words(
              "持有链接的人可在到期前读取笔记，后续同步的正文与图片同样可见。",
              "Anyone with the link can read the note until it expires, including content and images synced later.",
            );
    if (!confirm(message)) return;
    const call = ++generation;
    busy = true;
    failure = "";
    notice = "";
    unknown = new Set(unknown).add(row.note_id);
    const owner = session;
    try {
      const writing = writeShare(row.note_id, session.epoch, {
        action,
        expected_version: row.version,
        request_id: crypto.randomUUID(),
        ...(action === "revoke"
          ? {}
          : { expected_note_rev: row.note_rev, expires_in: expiration }),
      });
      shareWrites.set(owner, writing);
      const next = await writing;
      if (!alive || call !== generation) return;
      if (action === "rotate" && next.share?.url === row.share?.url) {
        throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
      }
      unknown.delete(row.note_id);
      unknown = new Set(unknown);
      shares = (shares ?? []).flatMap((item) =>
        item.note_id === next.note_id
          ? noteId || next.share
            ? [next]
            : []
          : [item],
      );
    } catch (error) {
      if (alive && call === generation) {
        failure = onError(error);
      }
    } finally {
      shareWrites.delete(owner);
      if (alive && call === generation) busy = false;
    }
  }

  async function copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      if (alive) notice = t("shareCopied");
    } catch {
      if (alive)
        failure = words(
          "无法写入剪贴板，请选中链接手动复制。",
          "Clipboard access failed. Select and copy the link.",
        );
    }
  }

  onMount(() => {
    dialog.showModal();
    void load();
  });
  onDestroy(() => {
    alive = false;
  });
</script>

<dialog
  bind:this={dialog}
  class="settings-sheet"
  aria-labelledby="settings-title"
  on:close={onClose}
>
  <header class="dialog-header">
    <h2 id="settings-title">{t("settings")}</h2>
    <button
      class="icon-button"
      type="button"
      aria-label={t("closeSettings")}
      on:click={() => dialog.close()}><Icon name="x" size={21} /></button
    >
  </header>
  <nav class="settings-tabs" aria-label={t("settingsSections")}>
    <button
      class:chosen={tab === "account"}
      type="button"
      on:click={() => select("account")}>{t("accountTab")}</button
    >
    <button
      data-testid="devices-tab"
      class:chosen={tab === "devices"}
      type="button"
      on:click={() => select("devices")}>{t("devicesTab")}</button
    >
    <button
      class:chosen={tab === "appearance"}
      type="button"
      on:click={() => select("appearance")}>{t("appearanceTab")}</button
    >
    <button
      class:chosen={tab === "editor"}
      type="button"
      on:click={() => select("editor")}>{t("editorSettings")}</button
    >
    <button
        data-testid="shares-tab"
        class:chosen={tab === "share"}
        type="button"
        on:click={() => {
          noteId = null;
          select("share");
        }}>{t("shareManage")}</button
      >
  </nav>
  <div class="settings-content" aria-busy={busy}>
    {#if failure}<p class="error-message" role="alert">
        {failure}
        <button class="small-button" type="button" on:click={() => void load()}
          >{t("retry")}</button
        >
      </p>{/if}
    {#if notice}<p class="quiet" role="status">{notice}</p>{/if}
    {#if tab === "account"}
      <dl class="details-list">
        <div>
          <dt>{t("username")}</dt>
          <dd>{session.username}</dd>
        </div>
        <div>
          <dt>{words("服务地址", "Server")}</dt>
          <dd>{location.host}</dd>
        </div>
        <div>
          <dt>{words("登录状态", "Session")}</dt>
          <dd>{words("已登录", "Signed in")}</dd>
        </div>
      </dl>
      {#if allowImages}
        <div class="setting-block">
          <div class="setting-heading">
            <h3>{t("imageCapacity")}</h3>
            <button
              class="small-button"
              type="button"
              disabled={busy}
              on:click={() => void load()}>{t("shareRefresh")}</button
            >
          </div>
          {#if quota}
            <meter
              min="0"
              max={Math.max(quota.quota_bytes, 1)}
              value={Math.min(quota.stored_bytes, quota.quota_bytes)}
              aria-label={t("imageCapacity")}
            ></meter>
            <p>
              {humanBytes(quota.stored_bytes)} / {humanBytes(quota.quota_bytes)}
            </p>
            {#if !quota.uploads_enabled}<p class="quiet">
                {words(
                  "此实例暂停上传，可继续查看已上传的图片。",
                  "Uploads are paused. Existing images can still be viewed.",
                )}
              </p>{/if}
          {:else if busy}<p class="quiet" role="status">
              {words("正在读取容量…", "Loading storage…")}
            </p>
          {:else}<p class="quiet">
              {words("图片容量暂不可用。", "Image storage is unavailable.")}
            </p>{/if}
        </div>
      {/if}
      <button
        class="outline-button danger"
        data-testid="logout"
        type="button"
        on:click={onLogout}
        ><Icon name="log-out" size={17} />{t("logout")}</button
      >
    {:else if tab === "devices"}
      <div class="setting-heading">
        <h3>{t("devicesTab")}</h3>
        <button
          class="small-button"
          type="button"
          disabled={busy}
          on:click={() => void load()}>{t("shareRefresh")}</button
        >
      </div>
      {#if busy && !devices}<p class="quiet" role="status">
          {t("devicesLoading")}
        </p>{/if}
      {#if devices}
        <ul class="management-list" data-testid="device-list">
          {#each devices as device (device.id)}
            <li>
              <div>
                <strong>{device.name}</strong
                >{#if device.id === session.device_id}<span
                    class="device-current">{t("currentDevice")}</span
                  >{/if}
                <small
                  >{words("最近活动", "Last active")}
                  {time(device.last_seen_at)}</small
                >
              </div>
              {#if !device.revoked_at}<button
                  class="small-button danger"
                  type="button"
                  disabled={busy}
                  on:click={() => void revoke(device)}>{t("revoke")}</button
                >{:else}<span class="quiet">{words("已吊销", "Revoked")}</span
                >{#if device.can_remove === true}<button
                    class="small-button danger"
                    type="button"
                    disabled={busy}
                    on:click={() => void forget(device)}
                    >{t("forgetDevice")}</button
                  >{/if}{/if}
            </li>
          {:else}<li class="quiet">{t("noDevices")}</li>{/each}
        </ul>
      {/if}
    {:else if tab === "appearance"}
      <div class="preference-fields">
        <label
          >{t("language")}
          <select
            value={preferences.language}
            on:change={(event) =>
              onPreference(
                "language",
                event.currentTarget.value as Preferences["language"],
              )}
          >
            <option value="system">{words("跟随系统", "System")}</option><option
              value="zh-CN">简体中文</option
            ><option value="en">English</option>
          </select>
        </label>
        <label
          >{t("appearance")}
          <select
            value={preferences.theme}
            on:change={(event) =>
              onPreference(
                "theme",
                event.currentTarget.value as Preferences["theme"],
              )}
          >
            <option value="system">{words("跟随系统", "System")}</option><option
              value="light">{words("浅色", "Light")}</option
            ><option value="dark">{words("深色", "Dark")}</option>
          </select>
        </label>
        <label
          >{t("timeZone")}
          <select
            value={preferences.timeZone}
            on:change={(event) =>
              onPreference(
                "timeZone",
                event.currentTarget.value as Preferences["timeZone"],
              )}
          >
            <option value="Asia/Shanghai">{words("上海", "Shanghai")}</option
            ><option value="UTC">UTC</option><option value="system"
              >{words("跟随系统", "System")}</option
            >
          </select>
        </label>
      </div>
    {:else if tab === "editor"}
      <div class="preference-fields">
        <label class="check-field"
          ><input
            type="checkbox"
            checked={preferences.markdownLintEnabled}
            on:change={(event) =>
              onPreference("markdownLintEnabled", event.currentTarget.checked)}
          />{t("markdownLint")}</label
        >
        <label class="check-field"
          ><input
            type="checkbox"
            checked={preferences.splitScrollSync}
            on:change={(event) =>
              onPreference("splitScrollSync", event.currentTarget.checked)}
          />{t("splitScrollSync")}</label
        >
        <label class="check-field"
          ><input
            type="checkbox"
            checked={preferences.outlineVisible}
            on:change={(event) =>
              onPreference("outlineVisible", event.currentTarget.checked)}
          />{t("outlineTitle")}</label
        >
      </div>
    {:else if tab === "share" && !manageShare}
      <h3>{t("shareManage")}</h3>
      <p class="quiet">{words("当前实例或账号未开放公开分享。你仍可在笔记菜单中导出文件。","Public sharing is unavailable for this instance or account. You can still export notes.")}</p>
    {:else if tab === "share"}
      {#if !allowShare}<p class="quiet">{words("本站已暂停公开分享。你仍可撤销已有链接。","Public sharing is paused. You can still revoke existing links.")}</p>{/if}
      <div class="setting-heading">
        <h3>{noteId ? noteTitle : t("shareManage")}</h3>
        <button
          class="small-button"
          type="button"
          disabled={busy}
          on:click={() => void load()}>{t("shareRefresh")}</button
        >
      </div>
      {#if busy && !shares}<p class="quiet" role="status">
          {t("shareLoading")}
        </p>{/if}
      {#if anchorMismatch}<p class="error-message">
          {words(
            "笔记已在其他设备更新，请返回查看后再分享。",
            "This note changed on another device. Review it before sharing.",
          )}
        </p>{/if}
      {#if shares}
        <ul class="management-list share-list" data-testid="share-list">
          {#each shares as row (row.note_id)}
            <li>
              {#if !noteId}<strong
                  >{noteTitles.get(row.note_id) ?? row.note_id}</strong
                >{/if}
              {#if row.share && !unknown.has(row.note_id)}
                <label class="share-url"
                  ><span>{words("分享链接", "Share link")}</span><input
                    readonly
                    aria-label={words("分享链接", "Share link")}
                    value={row.share.url}
                    on:click={(event) => event.currentTarget.select()}
                  /></label
                >
                <small
                  >{t("shareUntil", {
                    time: time(row.share.expires_at),
                  })}</small
                >
              {/if}
              <div class="inline-actions">
                {#if allowShare}<label
                  >{t("shareExpires")}
                  <select bind:value={expiration}
                    ><option value={86400}>{t("shareDays", { days: 1 })}</option
                    ><option value={604800}
                      >{t("shareDays", { days: 7 })}</option
                    ><option value={2592000}
                      >{t("shareDays", { days: 30 })}</option
                    ></select
                  ></label
                >
                {/if}
                {#if row.share}
                  {#if allowShare}<button
                    class="small-button"
                    type="button"
                    disabled={unknown.has(row.note_id)}
                    on:click={() =>
                      row.share &&
                      !unknown.has(row.note_id) &&
                      void copy(row.share.url)}
                    ><Icon name="copy" size={17} />{t("shareCopy")}</button
                  >
                  <button
                    class="small-button"
                    type="button"
                    disabled={busy || anchorMismatch || unknown.has(row.note_id)}
                    on:click={() =>
                      noteId
                        ? void share(row, "rotate")
                        : onOpenShareNote(row.note_id)}
                    >{t("shareRotate")}</button
                  >{/if}
                  <button
                    class="small-button danger"
                    type="button"
                    disabled={busy || unknown.has(row.note_id)}
                    on:click={() => void share(row, "revoke")}
                    >{t("shareRevoke")}</button
                  >
                {:else if allowShare}<button
                    class="primary-button"
                    data-testid="create-share"
                    type="button"
                    disabled={busy || anchorMismatch || unknown.has(row.note_id)}
                    on:click={() => void share(row, "create")}
                    >{t("shareCreate")}</button
                  >{/if}
                {#if !busy && unknown.has(row.note_id)}
                  <span class="quiet" role="status">
                    {words("状态未确认，请刷新后重试。", "State unconfirmed. Refresh and retry.")}
                  </span>
                {/if}
              </div>
            </li>
          {:else}<li class="quiet">{t("shareEmpty")}</li>{/each}
        </ul>
      {/if}
    {/if}
  </div>
</dialog>
