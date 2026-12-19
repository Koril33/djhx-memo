import type { PrepareCopy } from "../../desktop/src/lib/note-copy";
import { imageDimensions } from "./browser-images";

/** Single-note download uses the frozen editor contents, never the newest server revision. */
export function webCopy(
  _source: string,
  noteId: string | undefined,
  fetchImage: (hash: string, signal: AbortSignal) => Promise<Blob>,
  current: () => boolean,
): PrepareCopy {
  return async (_kind, signal) => {
    const check = () => {
      signal.throwIfAborted();
      if (!current()) throw Error("stale");
    };
    check();
    return {
      noteId,
      async getImage(hash) {
        check();
        const blob = await fetchImage(hash, signal);
        check();
        imageDimensions(await blob.arrayBuffer(), blob.type);
        return blob;
      },
      async save(blob, extension) {
        check();
        const a = document.createElement("a");
        a.download = "note." + extension;
        const url = URL.createObjectURL(blob);
        a.href = url;
        try {
          a.click();
        } finally {
          setTimeout(() => URL.revokeObjectURL(url), 30000);
        }
        return true;
      },
      dispose: async () => {},
    };
  };
}
