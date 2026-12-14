import { readFileSync } from 'node:fs';

// Resolved at build time: translations and themes never own download destinations.
export function downloads(file = new URL('../downloads.json', import.meta.url)) {
  const data = JSON.parse(readFileSync(file, 'utf8'));
  const version = /^0\.\d+\.\d+$/;
  if (!version.test(data.version)) throw new Error('Invalid release version');
  const suffixes = { windows: 'windows-x64-setup.exe', android: 'android.apk', linux: 'linux-amd64.deb' };
  const repository = 'https://github.com/Koril33/djhx-memo';
  const values = {
    MEMO_VERSION: data.version,
    MEMO_CLI_LINUX: `https://memo.djhx.site/downloads/releases/v${data.version}/mxm-${data.version}-linux-x64.tar.gz`,
    MEMO_CLI_WINDOWS: `https://memo.djhx.site/downloads/releases/v${data.version}/mxm-${data.version}-windows-x64.zip`,
    MEMO_REPOSITORY_URL: repository,
    MEMO_RELEASE_URL: `${repository}/releases/tag/v${data.version}`,
  };
  for (const [platform, suffix] of Object.entries(suffixes)) {
    const item = data.platforms[platform];
    if (!version.test(item.version) || item.asset !== `djhx-memo-${item.version}-${suffix}`) throw new Error(`Invalid ${platform} release asset`);
    values[`MEMO_${platform.toUpperCase()}_VERSION`] = item.version;
    values[`MEMO_${platform.toUpperCase()}_URL`] = `https://memo.djhx.site/downloads/releases/v${item.version}/${item.asset}`;
  }
  return { data, values };
}
