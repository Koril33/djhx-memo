import { isLargeNote } from './note-size';
import {
  bindProjection,
  projectDocument,
  withoutGrants,
  type Projection,
  type ProjectionResult,
} from './projection';

type Request = { input: Projection; ticket: number };
export type DisplayedDocument = ReturnType<typeof bindProjection> & {
  ticket: number;
  grants?: Projection['images'];
};

function same(a: Projection, b: Projection) {
  return (
    a.version === b.version &&
    a.source === b.source &&
    a.preview === b.preview &&
    a.outline === b.outline &&
    a.language === b.language &&
    a.interactive === b.interactive &&
    a.webImages === b.webImages &&
    a.status === b.status &&
    a.images === b.images &&
    a.highlights === b.highlights
  );
}

/** One in flight and one replaceable pending snapshot. Scope never crosses the
 * worker boundary. Only the ticket that reached the DOM may drive actions. */
export class ProjectionController {
  private serial = 0;
  private scope?: string;
  private latest?: Request;
  private running?: Request;
  private worker?: Worker;
  private unavailable = false;
  private closed = false;

  constructor(
    private publish: (frame: DisplayedDocument | null) => void,
    private spawn = () =>
      new Worker(new URL('./projection-worker.ts', import.meta.url), { type: 'module' }),
  ) {}

  submit(scope: string, input: Projection | null): number {
    if (this.closed) return 0;
    if (scope !== this.scope || !input) {
      this.scope = scope;
      this.stop();
      if (this.latest) this.publish(null);
      this.latest = undefined;
    }
    if (!input) return 0;
    if (this.latest && same(this.latest.input, input)) return this.latest.ticket;
    const request = { input, ticket: ++this.serial };
    this.latest = request;
    if (!isLargeNote(input.source)) {
      if (this.running) this.stop();
      this.local(request);
    } else if (!this.running) this.start(request);
    return request.ticket;
  }

  private local(job: Request) {
    this.finish(job, projectDocument(withoutGrants(job.input)));
  }

  private start(job: Request) {
    if (this.unavailable) return this.local(job);
    try {
      const worker = (this.worker ??= this.spawn());
      this.running = job;
      worker.onmessage = ({ data }) => {
        if (this.worker !== worker || this.running !== job || data.ticket !== job.ticket) return;
        if (data.failed) return this.fallback(worker);
        this.running = undefined;
        if (this.latest === job) this.finish(job, data.result);
        else if (this.latest) this.start(this.latest);
      };
      worker.onerror = worker.onmessageerror = () => this.fallback(worker);
      worker.postMessage({ ticket: job.ticket, input: withoutGrants(job.input) });
    } catch {
      this.fallback(this.worker);
    }
  }

  private fallback(worker?: Worker) {
    if (this.worker !== worker || this.closed) return;
    this.stop();
    this.unavailable = true;
    if (this.latest) this.local(this.latest);
  }

  private finish(job: Request, result: ProjectionResult) {
    if (this.latest !== job || this.closed) return;
    this.publish({
      ...bindProjection(result, job.input.images),
      ticket: job.ticket,
      grants: job.input.images,
    });
  }

  private stop() {
    this.worker?.terminate();
    this.worker = undefined;
    this.running = undefined;
  }

  destroy() {
    this.closed = true;
    this.latest = undefined;
    this.stop();
  }
}
