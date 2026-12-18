import type { Language } from './i18n';
import type { CodeHighlights } from './code-highlights';
import { localImageResource, type ImageNode } from './attachment-preview';
import { locateHeadings, type Heading } from './headings';
import { blockHtml, renderBlocks, type PreviewBlock } from './markdown';
import { privateImage } from './private-image';

/** Pure parsing inputs. Never include an account identifier, session or an
 * attachment capability in the message passed to the worker. */
export interface Projection {
  source: string;
  version: string;
  language: Language;
  interactive: boolean;
  preview: boolean;
  outline: boolean;
  webImages?: boolean;
  highlights?: CodeHighlights;
  images?: readonly ImageNode[];
  status?: 'preparing' | 'ready' | 'failed';
}

export interface ProjectionResult {
  blocks: PreviewBlock[];
  headings: Heading[];
}

export function projectDocument(input: Projection): ProjectionResult {
  return {
    headings: input.outline ? locateHeadings(input.source) : [],
    blocks: input.preview
      ? renderBlocks(
          input.source,
          input.interactive,
          input.version,
          input.language,
          input.highlights,
          input.images,
          input.webImages ? browserImage : undefined,
          input.status,
        )
      : [],
  };
}

function browserImage(destination: string, alt: string) {
  const image = privateImage(destination);
  return image && { ...image, alt, url: image.digest };
}

/** Replace native URLs by per-occurrence slots, even for repeated digests.
 * Invalid URLs stay invalid. Only the main thread can bind the original URL. */
export function withoutGrants(input: Projection): Projection {
  if (!input.images?.length) return input;
  const images = input.images.map((node, i) => ({
    ...node,
    url:
      node.url && localImageResource.test(node.url)
        ? 'djhx-image://localhost/' + String(i).padStart(36, '0')
        : null,
  }));
  return { ...input, images };
}

export function bindProjection(result: ProjectionResult, images?: readonly ImageNode[]) {
  if (images?.length) {
    // Only the renderer can generate an unescaped attachment attribute.
    const slot = / data-attachment-url="djhx-image:\/\/localhost\/(\d{36})"/g;
    for (const block of result.blocks) {
      if (!block.body.includes('data-attachment-url')) continue;
      block.body = block.body.replace(slot, (_, index: string) => {
        const url = images[Number(index)]?.url;
        return url && localImageResource.test(url) ? ' data-attachment-url="' + url + '"' : '';
      });
    }
  }
  return { ...result, markup: result.blocks.map(blockHtml).join('') };
}
