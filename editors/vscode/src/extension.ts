import { accessSync, constants } from 'node:fs';
import * as path from 'node:path';
import { commands, ExtensionContext, window, workspace } from 'vscode';
import { LanguageClient } from 'vscode-languageclient/node';
import { registerBuilds } from './build';

function executable(): string {
  const command = workspace.getConfiguration('printarium').get<string>('executablePath')!;
  if (path.isAbsolute(command)) return command;
  if (command !== 'prtm') throw Error('Set printarium.executablePath to an absolute path or prtm.');
  // Build in the project directory without searching it for an executable.
  for (const folder of (process.env.PATH ?? '').split(path.delimiter)) {
    if (!path.isAbsolute(folder)) continue;
    const file = path.join(folder, process.platform === 'win32' ? 'prtm.exe' : 'prtm');
    try {
      accessSync(file, constants.X_OK);
      return file;
    } catch { /* Continue along PATH. */ }
  }
  throw Error('Cannot find prtm. Set printarium.executablePath to its absolute path.');
}

let client: LanguageClient | undefined;
let pending = Promise.resolve();

export function activate(context: ExtensionContext) {
  const log = window.createOutputChannel('Printarium');
  const serverLog = window.createOutputChannel('Printarium Language Server');
  const watcher = workspace.createFileSystemWatcher('**/*.{pf,pm}');
  const options = { cwd: context.extensionPath, windowsHide: true, shell: false };

  function report(error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    log.appendLine(message);
    log.show(true);
    void window.showErrorMessage('Printarium: ' + message.split('\n')[0]);
  }

  function restart() {
    pending = pending.then(async () => {
      if (!workspace.isTrusted) return;
      await client?.dispose();
      client = new LanguageClient('printarium', 'Printarium',
        { command: executable(), args: ['lsp'], options },
        {
          documentSelector: ['pf', 'pm'].map(language => ({ language, scheme: 'file' })),
          outputChannel: serverLog,
          synchronize: { fileEvents: watcher },
        });
      await client.start();
    }).catch(report);
    return pending;
  }

  context.subscriptions.push(log, serverLog, watcher,
    commands.registerCommand('printarium.restartLanguageServer', restart),
    workspace.onDidGrantWorkspaceTrust(restart),
    workspace.onDidChangeWorkspaceFolders(restart),
    workspace.onDidChangeConfiguration(event => {
      if (event.affectsConfiguration('printarium.executablePath')) void restart();
    }),
  );
  registerBuilds(context, executable, log, report);
  return restart();
}

export async function deactivate() {
  await pending;
  await client?.dispose();
}
