import { describe, expect, it, vi } from 'vitest';
import { bindProjection, projectDocument, withoutGrants, type Projection } from './projection';
import { ProjectionController, type DisplayedDocument } from './projection-controller';

const digest = 'a'.repeat(64);
const uri = 'djhx:attachment/sha256/' + digest + '?w=2&h=3';
const ref = '![](' + uri + ')';
const slot = 'djhx-image://localhost/' + '0'.repeat(36);
const capabilities = [
  'djhx-image://localhost/11111111-1111-4111-8111-111111111111',
  'http://djhx-image.localhost/22222222-2222-4222-8222-222222222222',
];
function snapshot(urls: (string | null)[] = capabilities, large = false): Projection {
  const source = [
    '# A 🪴',
    ref,
    ref,
    '![untrusted](' + slot + ')',
    '<img data-attachment-url="' + slot + '" src="https://external.invalid/a.png">',
    'text data-attachment-url="' + slot + '"',
    '~~~\ndata-attachment-url="' + slot + '"\n~~~',
    '![remote](https://external.invalid/a.png)',
    '- [ ] task',
    large ? 'z'.repeat(132000) : '',
  ].join('\r\n\r\n');
  const first = source.indexOf(ref);
  const second = source.indexOf(ref, first + ref.length);
  return {
    source,
    version: '17',
    language: 'en',
    interactive: true,
    preview: true,
    outline: true,
    status: 'ready',
    images: [first, second].map((start, i) => ({
      start,
      end: start + ref.length,
      url: urls[i],
      width: 2,
      height: 3,
      alt: 'Alt data-attachment-url="' + slot + '"',
    })),
  };
}
function occurrences(markup: string) {
  return [...markup.matchAll(/ data-attachment-url="([^"]+)"/g)].map((match) => match[1]);
}

describe('projection capability boundary', () => {
  it('rebinds only exact CRLF occurrences, never user-authored slot names, image URLs or HTML', () => {
    const input = snapshot();
    const request = withoutGrants(input);
    for (const url of capabilities) expect(JSON.stringify(request)).not.toContain(url);
    const result = bindProjection(projectDocument(request), input.images);
    expect(occurrences(result.markup)).toEqual(capabilities);
    for (const url of capabilities) expect(result.markup.split(url)).toHaveLength(2);
    expect(result.markup).not.toContain('<img');
    expect(result.markup).not.toContain('src="https://');
    const line = input.source.replace(/\r\n/g, '\n').split('\n').indexOf('- [ ] task');
    expect(line).toBe(18);
    expect(result.markup).toContain('data-task-line="' + line + '"');
    expect(result.headings.map((h) => h.label)).toEqual(['A 🪴']);
  });

  it('never upgrades an invalid or unavailable grant, including synchronous worker fallback', () => {
    const receive = vi.fn<(document: DisplayedDocument | null) => void>();
    const controller = new ProjectionController(receive, () => {
      throw new Error('Unavailable');
    });
    for (const bad of [
      null,
      'https://external.invalid/remote',
      capabilities[0] + '" autofocus="true',
    ]) {
      const input = snapshot([bad, capabilities[1]], true);
      const ticket = controller.submit('same-session', input);
      const result = receive.mock.lastCall?.[0];
      expect(result?.ticket).toBe(ticket);
      expect(occurrences(result!.markup)).toEqual([capabilities[1]]);
      expect(result?.markup).not.toContain('autofocus="true"');
    }
    controller.destroy();
  });

  it('sends no authority or session to workers and rejects a late result after same-text re-entry', () => {
    const receive = vi.fn<(document: DisplayedDocument | null) => void>();
    type Packet = { input: Projection; ticket: number };
    const sent: Packet[] = [];
    const replies: (() => void)[] = [];
    const controller = new ProjectionController(receive, () => {
      const worker = {
        onmessage: null as ((event: MessageEvent) => void) | null,
        postMessage(packet: Packet) {
          const wire = structuredClone(packet);
          sent.push(wire);
          const notify = worker.onmessage!;
          replies.push(() =>
            notify(
              new MessageEvent('message', {
                data: { ticket: wire.ticket, result: projectDocument(wire.input) },
              }),
            ),
          );
        },
        terminate() {},
      };
      return worker as unknown as Worker;
    });
    controller.submit('private-session-A', snapshot(capabilities, true));
    const fresh = controller.submit('private-session-B', snapshot([capabilities[1], null], true));
    expect(sent).toHaveLength(2);
    const wire = JSON.stringify(sent);
    for (const url of capabilities) expect(wire).not.toContain(url);
    expect(wire).not.toContain('private-session');
    replies[1]();
    const current = receive.mock.lastCall?.[0];
    expect(current?.ticket).toBe(fresh);
    expect(occurrences(current!.markup)).toEqual([capabilities[1]]);
    replies[0]();
    expect(receive.mock.lastCall?.[0]).toBe(current);
    controller.destroy();
  });

  it('allows only the validated browser digest after capability recovery', () => {
    const input = { ...snapshot(), images: undefined };
    const render = (webImages: boolean) =>
      bindProjection(projectDocument({ ...input, webImages })).markup;
    expect(occurrences(render(false))).toEqual([]);
    expect(occurrences(render(true))).toEqual([digest, digest]);
  });
});
