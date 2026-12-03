import { randomUUID } from 'node:crypto';
import {
  expect,
  type APIRequestContext,
  type APIResponse,
  type BrowserContext,
} from '@playwright/test';

export type Account = { username: string; password: string };

export type Session = {
  device_id: string;
  epoch: string;
  session_tag: string;
  user_id: string;
  username: string;
};

export type Note = {
  id: string;
  content: string;
  deleted: boolean;
  purged: boolean;
  rev: string;
  conflict: { source_note_id: string; reason: string } | null;
};

export type Operation = {
  op_id: string;
  note_id: string;
  base_rev: string;
  content: string;
  deleted: boolean;
};

type Result = {
  status: string;
  rev?: string;
  seq?: string;
  conflict_note_id?: string;
  error?: { code: string };
};

const loopbackHost = /^(localhost|127\.(?:\d{1,3}\.){2}\d{1,3}|\[::1\])$/;

export function testOrigin() {
  const raw = process.env.DJHX_WEB_TEST_URL;
  if (!raw) throw new Error('DJHX_WEB_TEST_URL must identify the isolated Web test server');
  const url = new URL(raw);
  const loopback = loopbackHost.test(url.hostname);
  const isolatedTLS = url.protocol === 'https:' && (loopback || url.hostname.endsWith('.test'));
  const localHTTP = url.protocol === 'http:' && loopback;
  if (
    (!isolatedTLS && !localHTTP) ||
    url.pathname !== '/' ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  ) {
    throw new Error('DJHX_WEB_TEST_URL must be a bare loopback origin or an HTTPS .test origin');
  }
  return url.origin;
}

export function testContextOptions() {
  const baseURL = testOrigin();
  const origin = new URL(baseURL);
  const useSelfSigned = process.env.DJHX_WEB_TEST_SELF_SIGNED === '1';
  if (useSelfSigned && (origin.protocol !== 'https:' || !loopbackHost.test(origin.hostname))) {
    throw new Error('DJHX_WEB_TEST_SELF_SIGNED is only permitted for loopback HTTPS');
  }
  return { baseURL, ignoreHTTPSErrors: useSelfSigned };
}

export function account(second = false): Account {
  const suffix = second ? '_B' : '';
  const username = process.env[`DJHX_WEB_TEST_USER${suffix}`];
  const password = process.env[`DJHX_WEB_TEST_PASSWORD${suffix}`];
  if (!username || !password) throw new Error(`Missing isolated test account credentials${suffix}`);
  return { username, password };
}

export function status(response: APIResponse, expected: number) {
  expect(response.status()).toBe(expected);
}

export function sessionHeaders(session: Session) {
  return { 'X-Memo-Web-Session': session.session_tag };
}

export function writeHeaders(session: Session) {
  return {
    ...sessionHeaders(session),
    Origin: testOrigin(),
    'X-Memo-Protocol': '2',
    'X-Memo-Epoch': session.epoch,
  };
}

export async function authenticate(
  context: BrowserContext,
  credentials = account(),
  invite?: string,
) {
  const response = await context.request.post(invite ? '/web-api/register' : '/web-api/login', {
    headers: { Origin: testOrigin() },
    data: {
      ...credentials,
      device_id: randomUUID(),
      device_name: 'Isolated browser test',
      ...(invite ? { invite_code: invite } : {}),
    },
  });
  status(response, invite ? 201 : 200);
  expect(response.headers()['cache-control']).toContain('no-store');
  const body = (await response.json()) as Session;
  expect(Object.hasOwn(body, 'token')).toBe(false);
  expect(typeof body.session_tag === 'string' && body.session_tag.length > 0).toBe(true);
  return body;
}

export function operation(
  note_id: string,
  base_rev: string,
  content: string,
  deleted = false,
): Operation {
  return { op_id: randomUUID(), note_id, base_rev, content, deleted };
}

export async function send(
  request: APIRequestContext,
  session: Session,
  ops: Operation[],
  path = '/web-api/v1/sync/push',
) {
  const response = await request.post(path, {
    headers: writeHeaders(session),
    data: { epoch: session.epoch, ops },
  });
  status(response, 200);
  return ((await response.json()) as { results: Result[] }).results;
}

export async function readNote(
  request: APIRequestContext,
  session: Session,
  id: string,
): Promise<Note> {
  const response = await request.get(`/web-api/notes/${id}`, {
    headers: sessionHeaders(session),
  });
  status(response, 200);
  expect(response.headers()['cache-control']).toContain('no-store');
  return (await response.json()) as Note;
}
