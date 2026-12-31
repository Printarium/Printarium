// Loaded only in the disposable profile, outside extension development mode.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { commands, extensions, window, workspace } = require('vscode');

exports.activate = async function () {
  if (!process.env.PRTM_TRUST_PROBE || !workspace.workspaceFile ||
      path.relative(process.env.PRTM_TRUST_PROBE, workspace.workspaceFile.fsPath)) return;
  const root = path.dirname(workspace.workspaceFile.fsPath);
  try {
    assert.equal(workspace.isTrusted, false);
    const entry = path.join(workspace.workspaceFolders[0].uri.fsPath, 'restricted.pf');
    fs.writeFileSync(entry, 'emit []');
    const doc = await workspace.openTextDocument(entry);
    await window.showTextDocument(doc);
    assert.equal(doc.languageId, 'pf');
    const marks = path.join(path.dirname(entry), 'Printarium.pm');
    fs.writeFileSync(marks, 'entry Test "restricted.pf"');
    const pm = await workspace.openTextDocument(marks);
    assert.equal(pm.languageId, 'pm');
    fs.unlinkSync(marks);
    const ext = extensions.getExtension('printarium.printarium');
    await ext.activate();
    assert.equal(await commands.executeCommand('printarium.build'), undefined);
    assert(!fs.existsSync(path.join(path.dirname(entry), 'build')));
    fs.writeFileSync(path.join(root, 'restricted.txt'), 'OK');
  } catch (error) {
    fs.writeFileSync(path.join(root, 'restricted.txt'), error.stack);
  } finally {
    void commands.executeCommand('workbench.action.closeWindow');
  }
};
