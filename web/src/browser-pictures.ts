import type { PictureProvider } from '../../desktop/src/lib/image-viewer';
import { boundSessionTag } from './api';
import { imageDimensions } from './browser-images';

type Picker = (opts: {
  suggestedName: string;
  types: { description: string; accept: Record<string, string[]> }[];
}) => Promise<FileSystemFileHandle>;

function filePicker() {
  const api = window as Window & { showSaveFilePicker?: Picker };
  return window.isSecureContext && typeof api.showSaveFilePicker === 'function'
    ? api.showSaveFilePicker.bind(window)
    : undefined;
}

/** Convert only the clipboard representation, at the stored image dimensions. */
async function clipboardPng(blob: Blob, check: () => void): Promise<Blob> {
  if (blob.type === 'image/png') return blob;
  const bitmap = await createImageBitmap(blob);
  try {
    check();
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw Error('ATTACHMENT_COPY_FAILED');
    ctx.drawImage(bitmap, 0, 0);
    const png = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(
        (bytes) => (bytes ? resolve(bytes) : reject(Error('ATTACHMENT_COPY_FAILED'))),
        'image/png',
      ),
    );
    check();
    return png;
  } finally {
    bitmap.close();
  }
}

/** Use only data returned by getImage. View, preview and browser download own
 * independent URLs so evicting a thumbnail cannot invalidate the other two. */
export function browserPictures(
  cached: WeakMap<HTMLElement, Blob>,
  fetchImage: (digest: string, signal: AbortSignal) => Promise<Blob>,
  currentSession: () => string,
): PictureProvider {
  const pick = filePicker();
  return {
    picker: !!pick,
    openLink(url) {
      window.open(url, '_blank', 'noopener,noreferrer');
    },
    async load({ node, url }, signal) {
      const session = currentSession();
      function check() {
        signal.throwIfAborted();
        if (
          !session ||
          session !== boundSessionTag() ||
          !node.isConnected ||
          !url ||
          node.dataset.attachmentUrl !== url
        )
          throw Error('ATTACHMENT_UNAVAILABLE');
      }
      check();
      if (!url || !/^[a-f0-9]{64}$/.test(url)) throw Error('ATTACHMENT_UNAVAILABLE');
      const blob = cached.get(node) ?? (await fetchImage(url, signal));
      const mime = blob.type;
      if (mime !== 'image/png' && mime !== 'image/jpeg') throw Error('ATTACHMENT_UNAVAILABLE');
      const [width, height] = imageDimensions(await blob.arrayBuffer(), mime);
      check();
      const ext = mime === 'image/png' ? '.png' : '.jpg';
      const name = 'image' + ext;
      const src = URL.createObjectURL(blob);
      function download() {
        check();
        const link = document.createElement('a');
        link.download = name;
        link.href = URL.createObjectURL(blob);
        try {
          document.body.append(link);
          link.click();
        } finally {
          link.remove();
          const href = link.href;
          setTimeout(() => URL.revokeObjectURL(href), 30_000);
        }
      }
      return {
        width,
        height,
        mime,
        size: blob.size,
        src,
        download,
        release() {
          URL.revokeObjectURL(src);
        },
        async copy() {
          check();
          if (
            !window.isSecureContext ||
            typeof ClipboardItem !== 'function' ||
            !navigator.clipboard?.write
          )
            throw Error('ATTACHMENT_COPY_FAILED');
          // Safari requires write() itself to be in the original user gesture.
          const data = clipboardPng(blob, check);
          void data.catch(() => {});
          await navigator.clipboard.write([new ClipboardItem({ 'image/png': data })]);
        },
        async save() {
          check();
          if (!pick) {
            download();
            return 'requested';
          }
          let handle: FileSystemFileHandle;
          try {
            handle = await pick({
              suggestedName: name,
              types: [
                { description: mime === 'image/png' ? 'PNG' : 'JPEG', accept: { [mime]: [ext] } },
              ],
            });
          } catch (error) {
            if (error instanceof DOMException && error.name === 'AbortError') return 'cancelled';
            throw error;
          }
          check();
          const writer = await handle.createWritable();
          try {
            check();
            await writer.write(blob);
            check();
            await writer.close();
            return 'saved';
          } catch (error) {
            await writer.abort().catch(() => {});
            throw error;
          }
        },
      };
    },
  };
}
