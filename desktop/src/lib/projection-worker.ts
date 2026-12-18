import { projectDocument, type Projection } from './projection';

self.onmessage = (event: MessageEvent<{ ticket: number; input: Projection }>) => {
  const { ticket, input } = event.data;
  try {
    self.postMessage({ ticket, result: projectDocument(input) });
  } catch {
    self.postMessage({ ticket, failed: true });
  }
};
