import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

const repository = fileURLToPath(new URL('..', import.meta.url));
const apiTarget = process.env.DJHX_WEB_DEV_API ?? 'http://127.0.0.1:8080';
const dependencies = [
  'svelte',
  'marked',
  'markdownlint',
  'highlight.js',
  ...['commands', 'lang-markdown', 'language', 'lint', 'search', 'state', 'view'].map(
    (name) => `@codemirror/${name}`,
  ),
];

const bundled = new Set<string>();
function recordPackages(
  outputs: Record<string, { type: string; modules?: Record<string, unknown> }>,
) {
  for (const output of Object.values(outputs)) {
    for (const id of Object.keys(output.modules ?? {})) {
      const name = id.replaceAll('\\', '/').match(/.*\/node_modules\/((?:@[^/]+\/)?[^/]+)/)?.[1];
      if (name) bundled.add(name);
    }
  }
}

export default defineConfig({
  base: '/app/',
  plugins: [
    svelte(),
    {
      name: 'web-bundled-notices',
      generateBundle(_options, bundle) {
        recordPackages(bundle);
        this.emitFile({
          type: 'asset',
          fileName: 'bundled-packages.json',
          source: JSON.stringify([...bundled].sort()),
        });
      },
    },
  ],
  resolve: {
    dedupe: dependencies,
    alias: {
      'decode-named-character-reference': fileURLToPath(
        new URL('./node_modules/decode-named-character-reference/index.js', import.meta.url),
      ),
    },
  },
  worker: {
    format: 'es',
    plugins: () => [
      {
        name: 'web-worker-bundled-notices',
        generateBundle(_options, bundle) {
          recordPackages(bundle);
        },
      },
    ],
  },
  server: {
    port: 4173,
    strictPort: true,
    fs: { allow: [repository] },
    proxy: { '/web-api': { target: apiTarget } },
  },
  build: { target: 'es2022' },
  test: { include: ['src/**/*.test.ts'] },
});
