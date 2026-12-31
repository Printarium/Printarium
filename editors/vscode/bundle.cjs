const fs = require('node:fs');
const path = require('node:path');
const esbuild = require('esbuild');

fs.mkdirSync('../../build', { recursive: true });
const result = esbuild.buildSync({
  entryPoints: ['src/extension.ts'],
  outfile: 'dist/extension.js',
  platform: 'node',
  target: 'node18',
  format: 'cjs',
  bundle: true,
  external: ['vscode'],
  metafile: true,
  minify: true,
});

for (const icon of ['prtm.svg', 'prtm-dark.svg']) {
  fs.copyFileSync(path.join('../../assets', icon), path.join('dist', icon));
}
fs.copyFileSync('../../LICENSE', 'LICENSE.txt');

// Include licenses only for packages actually shipped inside the bundle.
const packages = new Set();
for (const file of Object.keys(result.metafile.inputs)) {
  const dir = file.match(/^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\//)?.[1];
  if (dir) packages.add(dir);
}
const notices = [...packages].sort().map(dir => {
  const { name, version } = JSON.parse(fs.readFileSync(path.join(dir, 'package.json')));
  const license = fs.readdirSync(dir).find(file => /^licen[cs]e(?:\.|$)/i.test(file));
  if (!license) throw Error('Missing license for ' + name);
  return name + ' ' + version + '\n' + fs.readFileSync(path.join(dir, license), 'utf8');
});
fs.writeFileSync('dist/ThirdPartyNotices.txt', notices.join('\n\n'));
