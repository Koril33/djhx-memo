import { native } from './bridge';
import type { Picture, PictureProvider } from './image-viewer';

type Result = Pick<Picture, 'width' | 'height' | 'mime' | 'size'> & { cancelled: boolean };

/** All native reads and writes are bound to the current preview's opaque grant. */
export const nativePictures: PictureProvider = {
  picker: true,
  async load({ url }, signal) {
    if (!url) throw Error('ATTACHMENT_UNAVAILABLE');
    const run = (action: 'info' | 'copy' | 'save') => {
      signal.throwIfAborted();
      return native<Result>('attachment_action', { url, action });
    };
    const info = await run('info');
    return {
      ...info,
      src: url,
      async copy() {
        await run('copy');
      },
      async save() {
        return (await run('save')).cancelled ? 'cancelled' : 'saved';
      },
    };
  },
  openLink(url) {
    void native('open_external', { url }).catch(() => {});
  },
};
