import { boundSessionTag } from './api';

// Minimal durable receipts for in-flight deletions and purges. The server is
// authoritative; these let a reload reconcile the same op_id instead of losing
// the rev needed for a strict undo or re-issuing with a new identity.

export interface PendingOp {
  kind: 'delete' | 'purge';
  id: string;
  baseRev: string;
  epoch: string;
  opId: string;
  content: string;
  deleted: boolean;
}

interface StoredOp extends PendingOp {
  accountId: string;
  sessionFingerprint: string;
  savedAt: number;
}

const dbName = 'djhx-memo.web.operations';
const storeName = 'pending';
const encoder = new TextEncoder();
let opening: Promise<IDBDatabase> | undefined;
let mutations: Promise<unknown> = Promise.resolve();

function queue<T>(operation: () => Promise<T>): Promise<T> {
  const applied = mutations.then(operation);
  mutations = applied.catch(() => undefined);
  return applied;
}

function database(): Promise<IDBDatabase> {
  if (opening) return opening;
  opening = new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(dbName, 1);
    request.onupgradeneeded = () => {
      const store = request.result.createObjectStore(storeName, { keyPath: ['accountId', 'opId'] });
      store.createIndex('account', 'accountId');
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error('Operation storage is blocked by another tab'));
  }).catch((error: unknown) => {
    opening = undefined;
    throw error;
  });
  return opening;
}

async function fingerprint() {
  const tag = boundSessionTag();
  if (!tag) return '';
  const hash = await crypto.subtle.digest('SHA-256', encoder.encode(`djhx memo operation\n${tag}`));
  return Array.from(new Uint8Array(hash), (n) => n.toString(16).padStart(2, '0')).join('');
}

export const operations = {
  async put(accountId: string, op: PendingOp): Promise<void> {
    const sessionFingerprint = await fingerprint();
    const record: StoredOp = { ...op, accountId, sessionFingerprint, savedAt: Date.now() };
    await queue(async () => {
      const db = await database();
      await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(storeName, 'readwrite');
        tx.objectStore(storeName).put(record);
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error ?? new Error('Operation transaction aborted'));
        tx.onerror = () => reject(tx.error);
      });
    });
  },

  async remove(accountId: string, opId: string): Promise<void> {
    await queue(async () => {
      const db = await database();
      await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(storeName, 'readwrite');
        tx.objectStore(storeName).delete([accountId, opId]);
        tx.oncomplete = () => resolve();
        tx.onabort = () => reject(tx.error ?? new Error('Operation transaction aborted'));
        tx.onerror = () => reject(tx.error);
      });
    });
  },

  async list(accountId: string): Promise<PendingOp[]> {
    await mutations;
    const db = await database();
    return new Promise<PendingOp[]>((resolve, reject) => {
      const tx = db.transaction(storeName, 'readonly');
      const read = tx.objectStore(storeName).index('account').getAll(accountId);
      read.onsuccess = () =>
        resolve(
          (read.result as StoredOp[]).sort((a, b) => b.savedAt - a.savedAt).map(
            ({ accountId: _a, sessionFingerprint: _s, savedAt: _t, ...op }) => op,
          ),
        );
      read.onerror = () => reject(read.error);
    });
  },
};
