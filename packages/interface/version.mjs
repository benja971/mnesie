// Met à jour l'empreinte des fichiers dans sw.js, pour que les téléphones prennent
// la nouvelle version. `--check` échoue si elle est périmée.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';

const read = (path) => readFileSync(new URL(path, import.meta.url));
const worker = read('sw.js').toString();
const files = [...worker.matchAll(/^ {2}'\/(.*)',$/gm)].map(([, file]) => file || 'index.html');
const hash = createHash('sha256');
for (const file of files) hash.update(`${file}\n`).update(read(file));
const line = `const VERSION = '${hash.digest('hex').slice(0, 16)}';`;

if (worker.includes(line)) process.exit(0);
if (process.argv.includes('--check')) {
  console.error('packages/interface/sw.js est périmé : lance « node packages/interface/version.mjs ».');
  process.exit(1);
}
writeFileSync(new URL('sw.js', import.meta.url), worker.replace(/^const VERSION = .*$/m, line));
