import { localImageResource, type ImageNode } from './attachment-preview';
import type { ImageFrame } from './native-frames';

export interface ImageLayout {
  nodes: readonly ImageNode[];
  grants?: ReadonlyMap<string, string>;
}

interface Snapshot {
  scope: string;
  source: string;
  layout: ImageLayout;
  // Literal, independently addressed references only. A reference definition,
  // comment or code example containing an extra ![ makes a draft ambiguous.
  references?: string[];
}

function references(source: string, nodes: readonly ImageNode[]) {
  const raw: string[] = [];
  let offset = 0;
  for (const { start, end, slot } of nodes) {
    if (!slot || source.indexOf('![', offset) !== start || end > source.length) return;
    const text = source.slice(start, end);
    if (!/^!\[[^\]\r\n]*\]\(djhx:attachment\/sha256\/[a-f0-9]{64}(?:\?[^()\s]+)?\)$/.test(text))
      return;
    raw.push(text);
    offset = end;
  }
  if (source.indexOf('![', offset) === -1) return raw;
}

/** Keep exact occurrences in order, including repeats. Offsets may move in a
 * text edit. Never infer eligibility from a digest or dimensions alone. */
function relocate(snapshot: Snapshot, source: string, checkOnly = false) {
  const { references: refs, layout } = snapshot;
  if (source === snapshot.source) return layout.nodes;
  if (!refs) return;
  let offset = 0;
  let shifted: ImageNode[] | undefined;
  for (let i = 0; i < refs.length; i++) {
    const start = source.indexOf('![', offset);
    if (start < 0 || !source.startsWith(refs[i], start)) return;
    offset = start + refs[i].length;
    if (!checkOnly && start !== layout.nodes[i].start) {
      shifted ??= layout.nodes.slice();
      shifted[i] = { ...layout.nodes[i], start, end: offset };
    }
  }
  if (source.indexOf('![', offset) === -1) return shifted ?? layout.nodes;
}

function consistent(layout: readonly ImageNode[], grants: readonly ImageNode[]) {
  return (
    layout.length === grants.length &&
    layout.every((node, i) => {
      const next = grants[i];
      return (
        !!node.slot &&
        !!next.url &&
        localImageResource.test(next.url) &&
        node.start === next.start &&
        node.end === next.end &&
        node.alt === next.alt &&
        node.width === next.width &&
        node.height === next.height
      );
    })
  );
}

/** Only the latest native receipt supplies readable URLs. During edits, pass
 * inert layout slots through the renderer and keep only already decoded pixels.
 * A changed security scope, failed receipt or ambiguous edit breaks continuity. */
export class ImageLayouts {
  private serial = 0;
  private snapshot?: Snapshot;
  private received?: readonly ImageNode[];

  project(scope: string, source: string, frame: ImageFrame | null): ImageLayout | undefined {
    if (!scope || scope !== this.snapshot?.scope || frame?.status === 'failed')
      this.snapshot = undefined;
    if (!scope) {
      this.received = undefined;
      return;
    }
    const fresh = frame?.status === 'ready' ? frame.nodes : undefined;
    const previous = this.snapshot;
    if (previous && previous.source === source && fresh === this.received) return previous.layout;
    this.received = fresh;
    const mapped = previous && relocate(previous, source);
    let nodes: readonly ImageNode[];
    if (mapped && (!fresh || consistent(mapped, fresh))) {
      nodes = mapped;
    } else {
      this.snapshot = undefined;
      if (!fresh?.length) return;
      const sequence = ++this.serial;
      nodes = fresh.map((node, i) => ({
        ...node,
        url: null,
        slot: node.url && localImageResource.test(node.url) ? sequence + '-' + i : undefined,
      }));
    }
    const grants = fresh ? new Map<string, string>() : undefined;
    fresh?.forEach((node, i) => {
      const slot = nodes[i].slot;
      if (slot && node.url) grants!.set(slot, node.url);
    });
    const layout = { nodes, grants };
    this.snapshot = {
      scope,
      source,
      layout,
      references: mapped === nodes ? previous?.references : references(source, nodes),
    };
    return layout;
  }

  /** Check the actual editor even before its debounced projection has arrived. */
  matches(source: string) {
    return !!this.snapshot && !!relocate(this.snapshot, source, true);
  }
}
