import { execFile } from 'node:child_process';
import { existsSync } from 'node:fs';
import * as path from 'node:path';
import { promisify } from 'node:util';
import {
  commands, ExtensionContext, OutputChannel, ProgressLocation, StatusBarAlignment,
  Uri, window, workspace,
} from 'vscode';

const execute = promisify(execFile);
const manifest = 'Printarium.pm';
const views = ['proof', 'artwork', 'tool', 'plates', 'softproof', 'model', 'textures', 'svg'];
type Selection = { entry?: string; export?: string; format?: string; view?: string; output?: string };
type Result = {
  entries: { key: string; file: string }[];
  exports: { name: string; entry: string; group: string; format: string }[];
  root: string | null;
  published: boolean;
  diagnostics: { message: string }[];
};

function activeProject() {
  const doc = window.activeTextEditor?.document;
  if (!doc || doc.uri.scheme !== 'file' || !['pf', 'pm'].includes(doc.languageId)) return;
  const file = doc.uri.fsPath;
  const root = workspace.getWorkspaceFolder(doc.uri)?.uri.fsPath ?? path.dirname(file);
  const project = doc.languageId === 'pm' ? file : path.join(root, manifest);
  if (existsSync(project)) return { root: path.dirname(project), file: project, configured: true };
  if (doc.languageId === 'pf') return { root: path.dirname(file), file, configured: false };
}

async function saveInputs(root: string) {
  const dirty = workspace.textDocuments.filter(doc => {
    if (!doc.isDirty || doc.uri.scheme !== 'file') return false;
    const rel = path.relative(root, doc.uri.fsPath);
    return !path.isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + path.sep);
  });
  if (!dirty.length) return true;
  const save = await window.showWarningMessage(
    'Save ' + dirty.length + ' modified file(s) in ' + root + '?',
    { modal: true }, 'Save and Continue');
  if (!save) return false;
  for (const doc of dirty) if (!await doc.save()) throw Error('Could not save ' + doc.fileName);
  return true;
}

export function registerBuilds(context: ExtensionContext, executable: () => string,
                               log: OutputChannel, report: (err: unknown) => void) {
  const selections = new Map<string, Selection>();
  const running = new Set<string>();
  const entryBar = window.createStatusBarItem(StatusBarAlignment.Left, 12);
  const exportBar = window.createStatusBarItem(StatusBarAlignment.Left, 11);
  const viewBar = window.createStatusBarItem(StatusBarAlignment.Left, 10);
  entryBar.command = 'printarium.selectEntry';
  exportBar.command = 'printarium.selectExport';
  viewBar.command = 'printarium.selectView';
  function refresh() {
    const project = activeProject();
    if (!workspace.isTrusted || !project) {
      entryBar.hide();
      exportBar.hide();
      viewBar.hide();
      return;
    }
    const selection = selections.get(project.file);
    entryBar.text = '$(files) ' + (selection?.entry ?? 'All entries');
    entryBar.tooltip = 'Printarium · Select Entry';
    exportBar.text = '$(export) ' + (selection?.export ?? 'All exports');
    exportBar.tooltip = 'Printarium · Select Export';
    viewBar.text = '$(target) ' + (selection?.view ?? 'Export files');
    viewBar.tooltip = 'Printarium · Select View';
    if (project.configured) {
      entryBar.show();
      exportBar.show();
    } else {
      entryBar.hide();
      exportBar.hide();
    }
    viewBar.show();
  }
  const manifests = workspace.createFileSystemWatcher('**/' + manifest);
  context.subscriptions.push(entryBar, exportBar, viewBar, manifests,
    manifests.onDidCreate(refresh), manifests.onDidDelete(refresh),
    workspace.onDidGrantWorkspaceTrust(refresh), workspace.onDidChangeWorkspaceFolders(refresh),
    window.onDidChangeActiveTextEditor(refresh));
  refresh();

  async function invoke(action: string, value?: string | null) {
    if (!workspace.isTrusted) return;
    const project = activeProject();
    if (!project) throw Error('Open a PF or PM file.');
    const { root, configured, file } = project;
    const selection = selections.get(file) ?? {};
    selections.set(file, selection);
    if (action === 'openOutput') {
      if (!selection.output || !existsSync(selection.output)) throw Error('Build this selection first.');
      const uri = Uri.file(selection.output);
      await commands.executeCommand(workspace.getWorkspaceFolder(uri) ? 'revealInExplorer' : 'revealFileInOS', uri);
      return uri;
    }
    if (action !== 'selectView' && !await saveInputs(root)) return;
    const settings = workspace.getConfiguration('printarium', Uri.file(file));
    const common = ['--json', file];

    async function run(args: string[]): Promise<Result> {
      if (running.has(root)) throw Error('Printarium is already running in ' + root);
      running.add(root);
      log.appendLine('prtm ' + args.join(' '));
      try {
        const { stdout, stderr } = await execute(executable(), args,
          { cwd: root, windowsHide: true, maxBuffer: 16 * 1024 * 1024 }
        ).catch(error => {
          if (error.code === 1 && error.stdout) return error;
          throw error;
        });
        if (stderr) log.append(stderr);
        const result = JSON.parse(stdout);
        if (result.schema !== 'printarium.result/3') throw Error('Expected a printarium.result/3 response from prtm.');
        log.appendLine(JSON.stringify(result, null, 2));
        if (!result.ok) throw Error(result.diagnostics[0]?.message ?? 'Printarium failed.');
        return result;
      } finally {
        running.delete(root);
      }
    }

    if (action === 'selectEntry' || action === 'selectExport' || action === 'selectView') {
      const entry = action === 'selectEntry';
      const output = action === 'selectExport';
      if ((entry || output) && !configured) throw Error('Open a PM project to make this selection.');
      const title = entry ? 'Entry' : output ? 'Export' : 'View';
      const reset = entry ? 'All entries' : output ? 'All exports' : 'Export files';
      const choices: { label: string; value: string; description?: string; format?: string }[] = entry ? (await run(['check', ...common])).entries.map(item => ({
        label: item.key, value: item.key, description: item.file,
      })) : output ? (await run(['check', ...common])).exports
        .filter(item => !selection.entry || selection.entry === item.entry)
        .map(item => ({
          label: item.name, value: item.name, format: item.format, description: item.entry + '.' + item.group + ' · ' + item.format,
        })) : views.filter(view => !selection.export || (selection.format !== 'glb' && view === 'proof')).map(label => ({ label, value: label }));
      if (value === undefined) {
        const pick = await window.showQuickPick([{ label: reset, value: null }, ...choices],
          { title: 'Printarium · ' + title });
        if (!pick) return;
        value = pick.value;
      }
      if (value !== null && !choices.some(c => c.value === value)) throw Error('Unknown selection: ' + value);
      if (entry) {
        selection.entry = value ?? undefined;
        selection.export = undefined;
        selection.format = undefined;
        selection.view = value === null ? undefined : 'proof';
      } else if (output) {
        selection.export = value ?? undefined;
        selection.format = choices.find(c => c.value === value)?.format;
        if (value && (selection.view !== 'proof' || selection.format === 'glb')) selection.view = undefined;
      } else selection.view = value ?? undefined;
      selection.output = undefined;
      refresh();
      return;
    }

    const args = [action === 'check' ? 'check' : 'build', ...common];
    if (selection.entry) args.push('--entry', selection.entry);
    if (action !== 'check') {
      if (action === 'plan') args.push('--plan');
      if (action === 'buildWithRecord') {
        const record = await window.showOpenDialog({
          title: 'Record for this build', filters: { JSON: ['json'] }, canSelectMany: false,
        });
        if (!record) return;
        args.push('--record', record[0].fsPath);
      }
      if (selection.export) args.push('--export', selection.export);
      if (selection.view) {
        args.push('--view', selection.view);
        if (selection.view === 'softproof') {
          const profile = settings.get<string>('softproofProfile') || await window.showInputBox({
            title: 'PM profile key for softproof',
          });
          if (!profile) return;
          args.push('--profile', profile);
        }
      } else if ((selection.entry || selection.export) && action !== 'plan') {
        const out = await window.showSaveDialog({
          title: 'Separate ZIP for this selection', filters: { ZIP: ['zip'] },
        });
        if (!out) return;
        args.push('--out', out.fsPath);
      }
    }
    log.show(true);
    const result = await window.withProgress({ location: ProgressLocation.Window, title: 'Printarium · ' + action },
      () => run(args));
    if (result.published && result.root) selection.output = path.resolve(root, result.root);
    return true;
  }

  for (const action of ['selectEntry', 'selectExport', 'selectView', 'check', 'plan', 'build', 'buildWithRecord', 'openOutput']) {
    context.subscriptions.push(commands.registerCommand('printarium.' + action,
      (value?: string | null) => invoke(action, value).catch(error => {
        report(error);
        return false;
      })));
  }
}
