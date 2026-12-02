// WebKitGTK hides an OS bitmap from `paste`, then supplies a local Blob URL in
// the trusted beforeinput event. Never interpret HTML from an ordinary clip.
export function generatedImageBlob(html: string, origin: string): string | null {
  if (html.length > 256) return null;
  const match = /^<img src="(blob:[^"<>\s]+)">$/.exec(html);
  const prefix = `blob:${origin}/`;
  const url = match?.[1];
  return url?.startsWith(prefix) &&
    /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(url.slice(prefix.length))
    ? url
    : null;
}

export async function readClipboardBlob(url: string): Promise<File> {
  const response = await fetch(url, { credentials: 'omit', redirect: 'error' });
  const size = Number(response.headers.get('content-length'));
  if (!response.ok || !Number.isSafeInteger(size) || size <= 0 || size > 64 * 1024 * 1024)
    throw new Error('ATTACHMENT_READ_FAILED');
  const blob = await response.blob();
  if (blob.size !== size || !blob.type.startsWith('image/'))
    throw new Error('ATTACHMENT_READ_FAILED');
  return new File([blob], 'clipboard', { type: blob.type });
}
