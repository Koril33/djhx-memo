import { localImageResource, type ImageNode } from './attachment-preview';

export interface ImageFrame {
  key: string;
  nodes: readonly ImageNode[];
  status: 'preparing' | 'ready' | 'failed';
  carriedFrom?: string;
}

/** Only the current snapshot can present a grant. A verified task-marker
 * toggle may carry its previous frame while acquiring replacement handles.
 * An empty preparation is already represented by the default placeholder. */
export function frameForPreview(
  frame: ImageFrame | null,
  version: string | undefined,
  key: string,
  carryFrom?: string,
): ImageFrame | null {
  if (!frame || !version || !key.startsWith(version + ':')) return null;
  if (frame.key !== key && frame.key !== carryFrom) return null;
  return frame.status === 'preparing' && !frame.nodes.length ? null : frame;
}

/** While a worker is running only preserve pixels from the same verified
 * layout or checkbox-only renewal. Revoke on any missing occurrence. */
export function withdrawImages(
  previous: readonly ImageNode[] | undefined,
  frame: Pick<ImageFrame, 'nodes' | 'carriedFrom'> | null,
): boolean {
  if (!previous?.length || previous === frame?.nodes) return false;
  if (!frame || previous.length !== frame.nodes.length) return true;
  if (previous[0].slot)
    return previous.some((node, i) => !node.slot || node.slot !== frame.nodes[i].slot);
  if (!frame.carriedFrom) return true;
  return previous.some((node, i) => {
    const next = frame.nodes[i];
    return (
      node.start !== next.start ||
      node.end !== next.end ||
      node.alt !== next.alt ||
      node.width !== next.width ||
      node.height !== next.height ||
      !next.url ||
      !localImageResource.test(next.url)
    );
  });
}

export interface ImageRequest {
  key: string;
  profileId: string;
  noteId: string;
  generation: string;
  selection?: string;
  carryFrom?: string;
}

interface ImageBridge {
  page(): Promise<string>;
  selection(profileId: string): Promise<string>;
  prepare(page: string, serial: number, requestJson: string | null): Promise<ImageNode[]>;
}

/** Key equality alone is not enough: A→B→A may still have a pending IPC
 * from the first A. Invalidate before each await and also on explicit clear. */
export class NativeFrames {
  private operation = 0;
  private serial = 0;
  private page?: Promise<string>;
  private retry?: ReturnType<typeof setTimeout>;
  private current: ImageRequest | null = null;
  private frame: ImageFrame | null = null;

  constructor(
    private bridge: ImageBridge,
    private publish: (frame: ImageFrame | null) => void,
  ) {}

  request(input: ImageRequest | null): void {
    if (input?.key === this.current?.key) return;
    this.current = input;
    void this.start(input, true);
  }

  retryCurrent() {
    if (this.current && this.frame?.status !== 'preparing') void this.start(this.current, false);
  }

  private show(value: ImageFrame | null) {
    this.frame = value;
    this.publish(value);
  }

  private async start(input: ImageRequest | null, allowRetry: boolean) {
    clearTimeout(this.retry);
    const op = ++this.operation;
    const stale = () => this.operation !== op;
    const carry =
      input?.carryFrom && input.carryFrom === this.frame?.key && this.frame.status === 'ready';
    const carried = carry ? this.frame?.nodes : undefined;
    const carriedFrom = carried ? input?.carryFrom : undefined;
    this.show(
      input ? { key: input.key, status: 'preparing', nodes: carried ?? [], carriedFrom } : null,
    );
    try {
      const page = await (this.page ??= this.bridge.page().catch((error) => {
        // A transport failure before first identification can be retried.
        this.page = undefined;
        throw error;
      }));
      if (stale()) return;
      // Fail closed before obtaining an optional selection anchor.
      if (!input?.selection) {
        await this.bridge.prepare(page, ++this.serial, null);
        if (stale() || !input) return;
      }
      const selection = input.selection ?? (await this.bridge.selection(input.profileId));
      if (stale()) return;
      const nodes = await this.bridge.prepare(
        page,
        ++this.serial,
        JSON.stringify({
          profile_id: input.profileId,
          selection_revision: selection,
          id: input.noteId,
          expected_generation: input.generation,
        }),
      );
      if (!stale()) this.show({ key: input.key, nodes, carriedFrom, status: 'ready' });
    } catch {
      if (stale()) return;
      if (allowRetry) {
        this.retry = setTimeout(() => {
          if (!stale()) void this.start(input, false);
        }, 350);
      } else if (input) {
        this.show({ key: input.key, nodes: [], status: 'failed' });
      }
    }
  }
}
