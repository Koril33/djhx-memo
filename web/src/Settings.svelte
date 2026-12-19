<script module lang="ts">
  // The modal can unmount while a write is in flight. A fresh instance must
  // not read and expose the old link before that session's write settles.
  const shareWrites = new WeakMap<import("./api").Session, Promise<unknown>>();
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import Icon from "../../desktop/src/Icon.svelte";
  import ShareTabs from "../../desktop/src/ShareTabs.svelte";
  import ShareControls from "../../desktop/src/ShareControls.svelte";
  import CopyPanel from "../../desktop/src/CopyPanel.svelte";
  import type { PrepareCopy } from "../../desktop/src/lib/note-copy";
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
  export let online = true;
  export let manageShare = false;
  export let allowImages = false;
  export let noteId: string | null = null;
  export let noteTitle = "";
  export let snapshot: {source:string; unsaved:boolean; prepare: PrepareCopy} | undefined = undefined;
  export let confirmed = false;
  export let waiting = false;
  export let failed = false;
  export let refreshing = false;
  export let onRefresh: () => Promise<void>;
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

  let sessionOwner = [session.session_tag, session.epoch].join("/");
  let imageAccess = allowImages;
  let shareAccess = [allowShare, manageShare, online, shareAnchor?.rev].join("/");
  let createdVersion = "";
  $: nextOwner = [session.session_tag, session.epoch].join("/");
  $: nextAccess = [allowShare, manageShare, online, shareAnchor?.rev].join("/");
  $: if (sessionOwner !== nextOwner || shareAccess !== nextAccess || imageAccess !== allowImages) {
    const switched = sessionOwner !== nextOwner;
    const shareChanged = shareAccess !== nextAccess;
    const imagesChanged = imageAccess !== allowImages;
    sessionOwner = nextOwner;
    shareAccess = nextAccess;
    imageAccess = allowImages;
    if (switched) devices = undefined;
    if (switched || imagesChanged) quota = undefined;
    if (switched || shareChanged) {
      shares = undefined;
      unknown = new Set();
    }

    // Initial permissions can arrive while a device request is pending.
    // Reset only the affected tab, but always invalidate the previous session.
    if (switched || (tab === "share" && shareChanged) || (tab === "account" && imagesChanged)) {
      generation++;
      failure = "";
      busy = false;
      if (dialog?.open && (tab !== "share" || (manageShare && !sendingCopy))) void load();
    }
  }
  let dialog: HTMLDialogElement;
  let alive = true;
  let devices: Device[] | undefined;
  let quota: Limits | undefined;
  let shares: Share[] | undefined;
  let busy = false;
  let failure = "";
  let notice = "";
  let sendingCopy = !!noteId && (!shareAnchor || !manageShare || (!confirmed && allowShare));
  $: single = tab === "share" && !!noteId && !!snapshot;
  $: links = manageShare && (!single || !!shareAnchor);
  $: if (single && !links && !sendingCopy) chooseTab(true);
  function chooseTab(value:boolean) {
    if (sendingCopy === value) return;
    sendingCopy = value;
    generation++;
    shares = undefined;
    busy = false;
    failure = "";
    notice = "";
    if (!sendingCopy) void load();
  }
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

  async function load(recheck = false): Promise<void> {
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
      } else if (current === "share" && manageShare && online && !sendingCopy) {
        if (recheck) {
          await onRefresh();
          await tick();
          if (!alive || call !== generation || owner !== session.session_tag) return;
        }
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
      if (alive && call === generation && owner === session.session_tag) {
        if (current === "share") shares = undefined;
        failure = onError(error);
      }
    } finally {
      if (alive && call === generation && owner === session.session_tag)
        busy = false;
    }
  }

  function select(next: Tab): void {
    sendingCopy = false;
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
    expiration: number,
  ): Promise<void> {
    if (action !== "revoke" && !noteId) {
      // Creating a link grants current-and-future image access; confirm the
      // actual note and revision before issuing it.
      onOpenShareNote(row.note_id);
      return;
    }
    if (busy || !online || !manageShare || unknown.has(row.note_id) || shareWrites.has(session) ||
        !shares?.includes(row) || sendingCopy) return;
    if (action !== "revoke" && (!allowShare || !confirmed || shareAnchor?.id !== row.note_id ||
        shareAnchor.rev !== row.note_rev)) {
      failure = t("shareChanged");
      return;
    }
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
      if (noteId) createdVersion = next.share ? next.version : "";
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
  class:single-share={single}
  aria-labelledby="settings-title"
  on:close={onClose}
>
  <header class="dialog-header">
    <h2 id="settings-title">{t(single ? "shareNote" : "settings")}</h2>
    {#if single && !sendingCopy && manageShare && online}
      <div class="setting-heading">
        <button type="button" class="icon-button" disabled={busy || refreshing}
          aria-label={t("shareRefresh")} title={t("shareRefresh")} on:click={() => void load(true)}>
          <Icon name="refresh-cw" size={17}/>
        </button>
      </div>
    {/if}
    <button
      class="icon-button"
      type="button"
      aria-label={t(single ? "close" : "closeSettings")}
      on:click={() => dialog.close()}><Icon name="x" size={21} /></button
    >
  </header>
  {#if single}
    <div class="share-title">
      <strong title={noteTitle}>{noteTitle}</strong>
      {#if links}
        <ShareTabs {language} copy={sendingCopy} onSelect={chooseTab}/>
      {/if}
    </div>
  {:else}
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
  {/if}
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
    {:else if tab === "share" && !online}
      <p class="quiet" role="status">{words("网络已断开，重新联网后请再试。","You’re offline. Reconnect and try again.")}</p>
    {:else if single && snapshot && sendingCopy}
      {#if snapshot.unsaved}<p class="quiet">{t("copyUnsaved")}</p>{/if}
      <CopyPanel {language} source={snapshot.source} prepare={snapshot.prepare}/>
    {:else if tab === "share" && !manageShare}
      <h3>{t("shareManage")}</h3>
      <p class="quiet">{words("当前实例或账号未开放公开分享。你仍可在笔记菜单中导出文件。","Public sharing is unavailable for this instance or account. You can still export notes.")}</p>
    {:else if tab === "share"}
      {#if !allowShare}<p class="quiet">{t("sharePaused")}</p>{/if}
      {#if !single}
      <div class="setting-heading">
        <h3>{t("shareManage")}</h3>
        <button class="small-button" type="button" disabled={busy}
          on:click={() => void load()}>{t("shareRefresh")}</button>
      </div>
      {/if}
      {#if busy && !shares}<p class="quiet" role="status">{t("shareLoading")}</p>{/if}
      {#if single && allowShare}
        <p role="status" class="share-status" data-review={t("shareReview")}>
          {#if failed && !confirmed}<span class="error-message">{t("shareSaveFailed")}</span>
          {:else if waiting}<span class="quiet">{t("shareSaving")}</span>
          {:else if !confirmed || anchorMismatch}<span class="error-message">{t("shareReview")}</span>{/if}
        </p>
      {/if}
      {#if shares}
        <ul class="management-list share-list" data-testid="share-list">
          {#each shares as row (row.note_id)}
            <li>
              {#if !noteId}<strong>{noteTitles.get(row.note_id) ?? row.note_id}</strong>{/if}
              {#key row.version}
                <ShareControls {row} {language} timeZone={preferences.timeZone}
                  {single}
                  paused={!allowShare} {busy}
                  unknown={unknown.has(row.note_id)}
                  imageHelp={createdVersion !== row.version && !!snapshot?.source.includes("djhx:attachment/sha256/")}
                  canPublish={!noteId || (!anchorMismatch && confirmed)}
                  onReview={noteId ? undefined : () => onOpenShareNote(row.note_id)}
                  onWrite={(op, seconds) => void share(row, op, seconds)} />
              {/key}
            </li>
          {:else}<li class="quiet">{t("shareEmpty")}</li>{/each}
        </ul>
      {/if}
      {#if single}
        <div class="share-footer">
        <button data-testid="shares-tab" class="small-button" type="button"
          on:click={()=>{noteId = null;select("share");}}>{t("shareManage")}</button>
        </div>
      {/if}
    {/if}
  </div>
</dialog>

<style>
  /* Keep the tab strip still when a pending link request resolves. Let
     the content grow downwards and scroll on short screens. */
  .single-share {
    --share-top: max(7.5dvh, calc(50dvh - 17rem));
    width:min(31rem,calc(100vw - 2rem));
    border-radius:14px;
    margin-block:var(--share-top) auto;
    max-height:min(48rem,calc(100dvh - var(--share-top) - max(1rem, 7.5dvh)));
  }
  .single-share .dialog-header { border-bottom:none; padding-block:1.15rem 0; }
  .single-share h2 {margin:0 auto 0 0; font-size:1.18rem; font-weight:600;}
  .share-title { margin:.05rem 1.3rem 0; display:grid; gap:1rem; min-width:0; grid-template-columns:minmax(0,1fr); }
  .share-title strong { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:.875rem; font-weight:400; color:var(--muted); }
  .single-share .settings-content, .share-list li { grid-template-columns:minmax(0,1fr); }
  .single-share .settings-content { padding-block:1rem 1.375rem; }
  /* A remote edit can arrive between pointerdown and pointerup. Size the
     status slot with its translated text so even wrapped lines can't move
     the Stop sharing button under the pointer. */
  .share-status {
    display:grid;
    grid-template-columns:minmax(0,1fr);
    margin-block:-.625rem;
    overflow-wrap:anywhere;
    font-size:.9rem;
    line-height:1.35;
  }
  .share-status::before, .share-status span { grid-area:1 / 1; }
  .share-status::before { content:attr(data-review); visibility:hidden; }
  .share-list li { display:grid; }
  .single-share .share-list li { padding:0; border:0; }
  .share-footer { display:flex; align-items:center; flex-wrap:wrap; }
  .share-footer button { background:transparent; color:var(--muted); border:0; font-size:.84rem; padding:0; }
  @media(max-width:600px) { .share-title { margin-inline:1rem; } }
</style>
