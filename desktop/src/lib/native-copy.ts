import { invoke } from '@tauri-apps/api/core';
import { call } from './bridge';
import type { Note } from './types';
import type { PrepareCopy } from './note-copy';
import { readImages } from './copy-archive';

/** Bind both input and destination to the same core selection. */
export function nativeCopy(profileId: string, note: Note | null, source: string): PrepareCopy {
  return async (kind, signal) => {
    const { selection_revision } = await call<{ selection_revision: string }>({
      action: 'attachment_editor_anchor',
      profile_id: profileId,
    });
    signal.throwIfAborted();
    const id = await invoke<string>('copy_begin', {
      profileId,
      selectionRevision: selection_revision,
      withImages: ['zip', 'pdf', 'png'].includes(kind) && source.includes('!['),
      requestJson: JSON.stringify({
        profile_id: profileId,
        selection_revision,
        content: source,
        id: note?.id,
        expected_generation: note?.generation,
        text_only: false,
      }),
    });
    const finish = () => invoke('copy_finish', { id, extension: null }).catch(() => undefined);
    signal.addEventListener(
      'abort',
      () => {
        void finish();
      },
      { once: true },
    );
    try {
      const parts: ArrayBuffer[] = [];
      let size = 0;
      while (true) {
        signal.throwIfAborted();
        const part = await invoke<ArrayBuffer>('copy_read', { id });
        if (!part.byteLength) break;
        size += part.byteLength;
        if (size > 144 * 1024 * 1024) throw Error('limit');
        parts.push(part);
      }
      const archive = new Blob(parts, { type: 'application/zip' });
      const images =
        archive.size && kind !== 'zip' ? await readImages(archive) : new Map<string, Blob>();
      return {
        archive: archive.size ? archive : undefined,
        getImage: async (hash) => {
          const b = images.get(hash);
          if (!b) throw Error('missing');
          return b;
        },
        async save(blob, extension) {
          for (let i = 0; i < blob.size; i += 65536) {
            signal.throwIfAborted();
            const bytes = await blob.slice(i, i + 65536).arrayBuffer();
            await invoke('copy_append', bytes, { headers: { 'x-copy-id': id } });
          }
          signal.throwIfAborted();
          return invoke<boolean>('copy_finish', { id, extension });
        },
        dispose: finish,
      };
    } catch (error) {
      await finish();
      throw error;
    }
  };
}
