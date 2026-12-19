// Marked resolves references and backslash escapes but leaves HTML entities
// in image destinations. Only ASCII can participate in an attachment URI.
export function decodeDestination(value: string): string {
  const names: Record<string, string> = {
    amp: '&',
    AMP: '&',
    colon: ':',
    sol: '/',
    quest: '?',
    equals: '=',
    period: '.',
    lowbar: '_',
  };
  return value.replace(
    /&(#\d{1,7}|#[xX][\da-fA-F]{1,6}|amp|AMP|colon|sol|quest|equals|period|lowbar);/g,
    (raw, key: string) => {
      if (key[0] !== '#') return names[key];
      const code = key[1].toLowerCase() === 'x' ? parseInt(key.slice(2), 16) : Number(key.slice(1));
      return code > 0 && code < 128 ? String.fromCharCode(code) : raw;
    },
  );
}

export function privateImage(destination: string) {
  const match =
    /^djhx:attachment\/sha256\/([a-f0-9]{64})(?:\?([a-z0-9-]+=[A-Za-z0-9._~-]*(?:&[a-z0-9-]+=[A-Za-z0-9._~-]*)*))?$/.exec(
      decodeDestination(destination),
    );
  if (!match) return null;
  const hints = new URLSearchParams(match[2]);
  const size = (key: string) => {
    const value = hints.get(key) ?? '';
    return /^[0-9]{1,5}$/.test(value) && +value <= 65535 && +value > 0 ? +value : null;
  };
  return { digest: match[1], width: size('w'), height: size('h') };
}
