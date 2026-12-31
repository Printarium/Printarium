// Run the packaged extension in a disposable profile, never the development tree.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const { VSCODE_EXECUTABLE: code, PRTM_EXECUTABLE: prtm } = process.env;
for (const [name, file] of Object.entries({ VSCODE_EXECUTABLE: code, PRTM_EXECUTABLE: prtm })) {
  assert(file && path.isAbsolute(file) && fs.statSync(file).isFile(), name + ' must be an absolute executable path');
}
const vsix = path.resolve(process.argv[2] || '');
assert(vsix.endsWith('.vsix') && fs.statSync(vsix).isFile(), 'Pass the packaged .vsix as the first argument');

// Newer Windows distributions put resources in a build-specific directory.
const bin = path.dirname(fs.realpathSync(code));
const cli = ['', ...fs.readdirSync(bin).filter(name => /^[a-f0-9]{10}$/i.test(name))]
  .map(dir => path.join(bin, dir, 'resources', 'app', 'out', 'cli.js'))
  .find(file => fs.existsSync(file));
assert(cli, 'VSCODE_EXECUTABLE must point to the desktop binary, not a shell launcher');

const temp = fs.realpathSync(os.tmpdir());
const root = fs.mkdtempSync(path.join(temp, 'prtm-vscode-'));
console.log('Isolated VS Code profile:', root);
const profile = path.join(root, 'profile');
const extensions = path.join(root, 'extensions');
const workspace = path.join(root, 'Printarium.code-workspace');
const harness = path.join(__dirname, 'harness');
const args = [
  '--user-data-dir', profile, '--extensions-dir', extensions,
  '--shared-data-dir', path.join(root, 'shared'),
  '--disable-updates', '--disable-telemetry', '--disable-experiments',
];
const env = { ...process.env };
for (const key of Object.keys(env)) {
  if (key.startsWith('VSCODE_') || key === 'ELECTRON_RUN_AS_NODE') delete env[key];
}

function run(argv, environment, timeout) {
  const child = spawnSync(code, argv, {
    cwd: root, env: environment, windowsHide: true, stdio: 'inherit', timeout,
  });
  if (child.error) throw child.error;
  assert.equal(child.status, 0, 'VS Code failed. Inspect ' + root);
}

fs.mkdirSync(path.join(profile, 'User'), { recursive: true });
fs.writeFileSync(path.join(profile, 'User', 'settings.json'), JSON.stringify({
  'printarium.executablePath': prtm,
  'security.workspace.trust.startupPrompt': 'never',
  'chat.disableAIFeatures': true,
  'extensions.autoUpdate': false,
  'extensions.autoCheckUpdates': false,
  'workbench.startupEditor': 'none',
  'git.enabled': false,
}));
const folders = ['Standalone', 'Café Press'].map(name => ({ path: path.join(root, name) }));
for (const folder of folders) fs.mkdirSync(folder.path);
fs.writeFileSync(workspace, JSON.stringify({ folders }));

run([cli, ...args, '--install-extension', vsix], { ...env, ELECTRON_RUN_AS_NODE: '1' }, 60000);
const launch = [...args, '--new-window', '--hidden-window',
  '--skip-welcome', '--skip-release-notes', '--skip-add-to-recently-opened',
  '--disable-crash-reporter', '--sync', 'off',
];
// Development windows can bypass Workspace Trust. Check a normal window first.
const probe = path.join(root, 'probe');
fs.mkdirSync(probe);
fs.copyFileSync(path.join(__dirname, 'restricted.cjs'), path.join(probe, 'restricted.cjs'));
fs.writeFileSync(path.join(probe, 'package.json'), JSON.stringify({
  ...require('./harness/package.json'), name: 'restricted', main: './restricted.cjs',
  description: 'Isolated workspace trust test', license: 'UNLICENSED',
  activationEvents: ['onStartupFinished'], capabilities: { untrustedWorkspaces: { supported: true } },
}));
const probeVSIX = path.join(root, 'restricted.vsix');
const packaged = spawnSync(process.execPath, [
  require.resolve('@vscode/vsce/vsce'), 'package', '--no-dependencies',
  '--skip-license', '--allow-missing-repository', '--out', probeVSIX,
], { cwd: probe, env, windowsHide: true, stdio: 'inherit' });
assert.equal(packaged.status, 0, 'Could not package trust probe');
run([cli, ...args, '--install-extension', probeVSIX], { ...env, ELECTRON_RUN_AS_NODE: '1' }, 60000);
run([...launch, workspace], { ...env, PRTM_TRUST_PROBE: workspace }, 45000);
assert.equal(fs.readFileSync(path.join(root, 'restricted.txt'), 'utf8'), 'OK');
console.log('Restricted workspace OK');
run([...launch, '--disable-workspace-trust', '--disable-extension=printarium-test.restricted',
  '--extensionDevelopmentPath=' + harness, '--extensionTestsPath=' + path.join(harness, 'suite.cjs'),
  workspace,
], env, 120000);

// Do not mistake a CLI handoff or an early window exit for a successful test.
const report = JSON.parse(fs.readFileSync(path.join(root, 'passed.json'), 'utf8'));
assert.equal(report.version, require('../package.json').version, 'Rebuild the VSIX with npm run package.');
console.log('Installed VSIX smoke test passed:', report);
assert.equal(path.dirname(fs.realpathSync(root)), temp);
fs.rmSync(root, { recursive: true, maxRetries: 8, retryDelay: 250 });
