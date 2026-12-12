import { get, writable } from 'svelte/store';
import type { EditorSession } from './editor-session';

/** Distinguish local save failures from native authorization or installer errors. */
export async function installAfterSave(
  editor: Pick<EditorSession, 'finishLifecycle'>,
  install: () => Promise<unknown>,
): Promise<void> {
  let handedOff = false;
  try {
    await editor.finishLifecycle(() => {
      handedOff = true;
      return install();
    });
  } catch (error) {
    if (!handedOff) throw new Error('UPDATE_SAVE', { cause: error });
    throw error;
  }
}

// Native work outlives a settings tab. Keep its receipt barrier across component remounts.
export const updateCommandPending = writable(false);
export const sourceChangePending = writable(false);
export const policyChangePending = writable(false);
let receipt: Promise<unknown> | undefined;
export async function runUpdateCommand<T>(work: () => Promise<T>): Promise<T | undefined> {
  if (get(updateCommandPending) || get(sourceChangePending) || get(policyChangePending))
    return undefined;
  return execute(work);
}
async function execute<T>(work: () => Promise<T>): Promise<T> {
  updateCommandPending.set(true);
  const job = (async () => {
    try {
      return await work();
    } finally {
      updateCommandPending.set(false);
    }
  })();
  receipt = job.catch(() => undefined);
  return job;
}
/**
 * Dispatch intent immediately, even during transfer. The native coordinator
 * distinguishes a source change, a stop policy and a user cancellation. Do
 * not synthesize a cancel here: it suppresses this version until restart.
 */
export async function runUpdateChange<T>(
  kind: 'source' | 'preferences',
  work: () => Promise<T>,
): Promise<T | undefined> {
  if (get(sourceChangePending) || get(policyChangePending)) return undefined;
  const pending = kind === 'source' ? sourceChangePending : policyChangePending;
  const previous = receipt;
  pending.set(true);
  try {
    return await work();
  } finally {
    // A newer native reply may arrive before the old IPC receipt.
    await previous;
    pending.set(false);
  }
}
