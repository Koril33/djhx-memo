import { boundSessionTag } from './api';

export interface Draft {
  id: string;
  baseRev: string;
  epoch: string;
  content: string;
  opId?: string;
  frozenContent?: string;
  sessionTag?: string;
  savedAt?: number;
  storageKey?: string;
}

interface StoredDraft extends Omit<Draft, 'sessionTag' | 'savedAt' | 'storageKey'> {
  accountId: string;
  tabId: string;
  sessionFingerprint?: string;
  savedAt: number;
  bytes: number;
}

const storeName = 'drafts';
const maxAge = 7 * 24 * 60 * 60 * 1000;
const maxBytes = 8 * 1024 * 1024;
const maxDrafts = 32;
const encoder = new TextEncoder();
let opening: Promise<IDBDatabase> | undefined;
let tabId: string | undefined;
let mutations: Promise<unknown> = Promise.resolve();

function tab(): string {
  return (tabId ??= crypto.randomUUID());
}

function queue<T>(operation: () => Promise<T>): Promise<T> {
  const applied = mutations.then(operation);
  mutations = applied.catch(() => undefined);
  return applied;
}

function database(): Promise<IDBDatabase> {
  if (opening) return opening;
  opening = new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open('djhx-memo.web.unconfirmed', 1);
    request.onupgradeneeded = () => {
      const records = request.result.createObjectStore(storeName, {
        keyPath: ['accountId', 'id', 'tabId'],
      });
      records.createIndex('account', 'accountId');
    };
    request.onsuccess = () => {
      request.result.onversionchange = () => {
        request.result.close();
        opening = undefined;
      };
      resolve(request.result);
    };
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error('Draft storage is blocked by another tab'));
  }).catch((error: unknown) => {
    opening = undefined;
    throw error;
  });
  return opening;
}

async function fingerprint(tag?: string) {
  if (!tag) return undefined;
  const hash = await crypto.subtle.digest(
    'SHA-256',
    encoder.encode(`djhx memo draft receipt\n${tag}`),
  );
  return Array.from(new Uint8Array(hash), (n) => n.toString(16).padStart(2, '0')).join('');
}

async function editRecords<T>(
  accountId: string,
  process: (records: StoredDraft[], store: IDBObjectStore) => T,
): Promise<T> {
  const db = await database();
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction(storeName, 'readwrite');
    const store = tx.objectStore(storeName);
    const read = store.index('account').getAll(accountId);
    let result: T;
    let problem: unknown;
    read.onsuccess = () => {
      try {
        const active: StoredDraft[] = [];
        const cutoff = Date.now() - maxAge;
        for (const record of read.result as StoredDraft[]) {
          if (record.savedAt < cutoff) store.delete([accountId, record.id, record.tabId]);
          else active.push(record);
        }
        result = process(active, store);
      } catch (error) {
        problem = error;
        tx.abort();
      }
    };
    tx.oncomplete = () => resolve(result);
    tx.onabort = () => reject(problem ?? tx.error ?? new Error('Draft transaction aborted'));
    tx.onerror = () => reject(problem ?? tx.error);
  });
}

async function project(records: StoredDraft[]): Promise<Draft[]> {
  const current = boundSessionTag();
  const comparable = await fingerprint(current);
  return records.map(
    ({ sessionFingerprint, accountId: _accountId, tabId, bytes: _bytes, ...draft }) => ({
      ...draft,
      storageKey: tabId,
      sessionTag:
        current && comparable === sessionFingerprint && boundSessionTag() === current
          ? current
          : undefined,
    }),
  );
}

export const drafts = {
  write(accountId: string, draft: Draft): Promise<void> {
    const { sessionTag, storageKey: _storageKey, ...fields } = draft;
    const tabId = tab();
    const savedAt = Date.now();
    return queue(async () => {
      const sessionFingerprint = await fingerprint(sessionTag);
      const bytes =
        encoder.encode(fields.content).length + encoder.encode(fields.frozenContent ?? '').length;
      const entry: StoredDraft = {
        ...fields,
        accountId,
        tabId,
        sessionFingerprint,
        bytes,
        savedAt,
      };
      await editRecords(accountId, (records, store) => {
        const others = records.filter((row) => row.id !== draft.id || row.tabId !== tabId);
        if (
          others.length >= maxDrafts ||
          others.reduce((sum, row) => sum + row.bytes, bytes) > maxBytes
        ) {
          throw new Error('Account draft storage limit reached');
        }
        store.put(entry);
      });
    });
  },

  remove(accountId: string, noteId: string, storageKey = tab()): Promise<void> {
    return queue(() =>
      editRecords(accountId, (_records, store) => {
        store.delete([accountId, noteId, storageKey]);
      }),
    );
  },

  async list(accountId: string): Promise<Draft[]> {
    await mutations;
    return project(
      await editRecords(accountId, (records) => records.sort((a, b) => b.savedAt - a.savedAt)),
    );
  },
};
