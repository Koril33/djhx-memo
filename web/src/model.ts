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
  writeId?: string;
}

interface StoredDraft {
  accountId: string;
  id: string;
  tabId: string;
  session: string;
  baseRev: string;
  epoch: string;
  content: string;
  opId?: string;
  frozenContent?: string;
  savedAt: number;
  bytes: number;
  writeId?: string;
}

const storeName = 'drafts';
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
    // Version 2 keys drafts by session so a re-login cannot overwrite or delete
    // another session's unconfirmed copy. The pre-release store is rebuilt.
    const request = indexedDB.open('djhx-memo.web.unconfirmed', 2);
    request.onupgradeneeded = () => {
      const records = request.result;
      if (records.objectStoreNames.contains(storeName)) records.deleteObjectStore(storeName);
      const store = records.createObjectStore(storeName, {
        keyPath: ['accountId', 'id', 'tabId', 'session'],
      });
      store.createIndex('account', 'accountId');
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
  if (!tag) return '';
  const hash = await crypto.subtle.digest('SHA-256', encoder.encode(`djhx memo draft receipt\n${tag}`));
  return Array.from(new Uint8Array(hash), (n) => n.toString(16).padStart(2, '0')).join('');
}

function encodeKey(tabId: string, session: string): string {
  return `${tabId}\u0000${session}`;
}

function decodeKey(storageKey: string): { tabId: string; session: string } {
  const separator = storageKey.indexOf('\u0000');
  if (separator > 0) return { tabId: storageKey.slice(0, separator), session: storageKey.slice(separator + 1) };
  return { tabId: storageKey, session: '' };
}

// The queue can outlive the initiating account. Pin every key to the caller.
async function draftKey(tag?: string): Promise<{ tabId: string; session: string }> {
  if (!tag) throw new Error('Missing draft session');
  return { tabId: tab(), session: await fingerprint(tag) };
}

function entry(accountId: string, draft: Draft, tabId: string, session: string): StoredDraft {
  const { sessionTag: _sessionTag, storageKey: _storageKey, ...fields } = draft;
  const bytes =
    encoder.encode(fields.content).length + encoder.encode(fields.frozenContent ?? '').length;
  return { ...fields, accountId, tabId, session, bytes, savedAt: Date.now(), writeId: crypto.randomUUID() };
}

function matchesSnapshot(row: StoredDraft, expected: Draft): boolean {
  // Older records predate write IDs. Equal wall-clock timestamps alone do
  // not distinguish two edits made by the same tab within one millisecond.
  if (row.writeId !== undefined || expected.writeId !== undefined)
    return row.writeId === expected.writeId;
  return row.baseRev === expected.baseRev &&
    row.epoch === expected.epoch &&
    row.savedAt === expected.savedAt &&
    row.content === expected.content &&
    row.opId === expected.opId &&
    row.frozenContent === expected.frozenContent;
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
        result = process(read.result as StoredDraft[], store);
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
    ({ session, accountId: _accountId, tabId, bytes: _bytes, ...draft }) => ({
      ...draft,
      storageKey: encodeKey(tabId, session),
      sessionTag:
        current && comparable === session && boundSessionTag() === current ? current : undefined,
    }),
  );
}

export const drafts = {
  // Count only the final set. A conflict moves the current tab's entry without
  // consuming another slot, and a failed write must leave its source intact.
  update(
    accountId: string,
    draft: Draft & { sessionTag: string },
    { fromId, clear }: { fromId?: string; clear: boolean },
  ): Promise<void> {
    return queue(async () => {
      const key = await draftKey(draft.sessionTag);
      const record = clear ? null : entry(accountId, draft, key.tabId, key.session);
      await editRecords(accountId, (records, store) => {
        if (fromId) store.delete([accountId, fromId, key.tabId, key.session]);
        if (!record) {
          store.delete([accountId, draft.id, key.tabId, key.session]);
          return;
        }
        const others = records.filter(
          (row) =>
            (row.id !== draft.id && row.id !== fromId) ||
            row.tabId !== key.tabId ||
            row.session !== key.session,
        );
        if (
          others.length >= maxDrafts ||
          others.reduce((sum, row) => sum + row.bytes, record.bytes) > maxBytes
        ) {
          throw new Error('Account draft storage limit reached');
        }
        store.put(record);
      });
    });
  },

  // The original tab can still edit this key after another tab opens its
  // recovery list. Compare and delete under the same IndexedDB write lock.
  remove(accountId: string, noteId: string, sessionTag: string, expected?: Draft): Promise<boolean> {
    return queue(async () => {
      if (expected && (!expected.storageKey || expected.id !== noteId)) return false;
      const key = expected?.storageKey ? decodeKey(expected.storageKey) : await draftKey(sessionTag);
      return editRecords(accountId, (records, store) => {
        if (expected) {
          const row = records.find(
            (item) => item.id === noteId && item.tabId === key.tabId && item.session === key.session,
          );
          if (!row) return true;
          if (!matchesSnapshot(row, expected)) return false;
        }
        store.delete([accountId, noteId, key.tabId, key.session]);
        return true;
      });
    });
  },

  async list(accountId: string): Promise<Draft[]> {
    await mutations;
    return project(
      await editRecords(accountId, (records) => records.sort((a, b) => b.savedAt - a.savedAt)),
    );
  },
};
