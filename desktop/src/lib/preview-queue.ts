/** Coalesce only the visible Markdown projection. The caller keeps editor
 * transactions and the save clock entirely independent of these timers. */
export function previewQueue<T extends { version: string | number }>(
  publish: (snapshot: T) => void,
) {
  let idle: ReturnType<typeof setTimeout> | undefined;
  let maximum: ReturnType<typeof setTimeout> | undefined;
  let pending: T;
  let wasComposing = false;
  let identity: string | undefined;
  let version: T['version'] | undefined;

  function cancel() {
    clearTimeout(idle);
    clearTimeout(maximum);
    idle = maximum = undefined;
  }
  function flush() {
    if (idle === undefined) return;
    cancel();
    publish(pending);
  }
  return {
    submit(snapshot: T, scope: string, composing: boolean, immediate = false) {
      const changed = identity !== scope;
      identity = scope;
      const committed = wasComposing && !composing;
      wasComposing = composing;
      if (composing) {
        cancel();
        version = undefined;
        return;
      }
      if (!changed && !committed && version === snapshot.version) return;
      version = snapshot.version;
      if (immediate || changed || committed) {
        cancel();
        publish(snapshot);
        return;
      }
      pending = snapshot;
      clearTimeout(idle);
      idle = setTimeout(flush, 120);
      maximum ??= setTimeout(flush, 500);
    },
    flush,
    cancel,
  };
}
