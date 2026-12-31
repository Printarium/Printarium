const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');
const vscode = require('vscode');
const { commands, languages, window, workspace } = vscode;

const prtm = (name, ...args) => commands.executeCommand('printarium.' + name, ...args);
const uri = (dir, file) => vscode.Uri.joinPath(dir.uri, file);
const write = (dir, file, text) => fs.writeFileSync(uri(dir, file).fsPath, text);
const show = file => window.showTextDocument(file, { preview: false });

async function expectEventually(name, test) {
  const until = Date.now() + 15000;
  do {
    if (await test()) return;
    await new Promise(resolve => setTimeout(resolve, 100));
  } while (Date.now() < until);
  assert.fail('Timed out waiting for ' + name);
}

async function expectToken(doc, spelling, role) {
  const legend = await commands.executeCommand('vscode.provideDocumentSemanticTokensLegend', doc.uri);
  const tokens = await commands.executeCommand('vscode.provideDocumentSemanticTokens', doc.uri);
  assert(legend && tokens?.data.length, 'No semantic tokens for ' + doc.languageId);
  const data = tokens.data;
  let line = 0, column = 0;
  for (let i = 0; i < data.length; i += 5) {
    line += data[i];
    column = (data[i] ? 0 : column) + data[i + 1];
    if (doc.lineAt(line).text.slice(column, column + data[i + 2]) === spelling) {
      assert.equal(legend.tokenTypes[data[i + 3]], role, spelling);
      return;
    }
  }
  assert.fail('Missing semantic token ' + spelling);
}

// Check ranking, word replacement and snippet expansion in an unfinished document.
async function acceptCompletion(dir, name, before, typed, expected, after = '', stops = []) {
  write(dir, name, before + after);
  const editor = await show(uri(dir, name));
  const doc = editor.document;
  const cursor = doc.positionAt(before.length);
  editor.selection = new vscode.Selection(cursor, cursor);
  await commands.executeCommand('type', { text: typed });
  const partial = doc.getText();
  await commands.executeCommand('editor.action.triggerSuggest');
  await expectEventually('accepting ' + typed, async () => {
    await commands.executeCommand('acceptSelectedSuggestion');
    return doc.getText() !== partial;
  });
  assert.equal(doc.getText(), before + expected + after);
  for (const [i, value] of stops.entries()) {
    if (i) await commands.executeCommand('jumpToNextSnippetPlaceholder');
    assert.equal(doc.getText(editor.selection), value, 'Tab stop ' + (i + 1));
  }
  await commands.executeCommand('leaveSnippet');
  await commands.executeCommand('workbench.action.revertAndCloseActiveEditor');
}

// Read the providers through VS Code's public command surface. Keep the edits
// as proposals so each check sees the same buffers and on-disk sources.
function preview(doc, edits) {
  let text = doc.getText();
  for (const { range, newText } of edits.slice().sort((a, b) => b.range.start.compareTo(a.range.start))) {
    text = text.slice(0, doc.offsetAt(range.start)) + newText + text.slice(doc.offsetAt(range.end));
  }
  return text;
}

async function checkLanguageTools(dir) {
  const run = (id, ...args) => commands.executeCommand('vscode.execute' + id + 'Provider', ...args);
  const formatting = { tabSize: 2, insertSpaces: true };
  const folder = { uri: uri(dir, 'language-tools') };
  fs.mkdirSync(folder.uri.fsPath);
  write(folder, 'measure.pf', 'fixtureWidth(): Length = 27mm\n');
  write(folder, 'proof.pf', 'import measure as guide\nmeasure=guide.fixtureWidth()\n' +
    'ink=rgb("#12659A")\nemit signedProof=[frame(size(measure,12mm),[])]\n');
  write(folder, 'Printarium.pm', 'entry FixtureCard "proof.pf"\n' +
    'export FixturePDF from FixtureCard . signedProof\n    take   art\n');
  const pf = (await show(uri(folder, 'proof.pf'))).document;
  const pm = (await show(uri(folder, 'Printarium.pm'))).document;
  for (const [doc, names] of [[pf, ['measure', 'signedProof']], [pm, ['FixtureCard', 'FixturePDF']]]) {
    const outline = await run('DocumentSymbol', doc.uri);
    for (const name of names) assert(outline.some(item => item.name === name), 'Missing symbol ' + name);
  }
  const symbols = await run('WorkspaceSymbol', 'fixture');
  for (const name of ['fixtureWidth', 'FixturePDF']) {
    assert(symbols.some(item => item.name === name), 'Workspace search missed ' + name);
  }
  const formatted = await run('FormatDocument', pm.uri, formatting);
  assert.equal(preview(pm, formatted), 'entry FixtureCard "proof.pf"\n' +
    'export FixturePDF from FixtureCard.signedProof\n  take art\n');
  const selected = await run('FormatRange', pf.uri, pf.lineAt(1).range, formatting);
  assert.equal(preview(pf, selected), pf.getText().replace('measure=', 'measure = '));
  const at = word => pf.positionAt(pf.getText().indexOf(word) + 1);
  const hover = await run('Hover', pf.uri, at('size('));
  const docs = hover.flatMap(h => h.contents.map(c => c.value ?? c)).join('\n');
  assert.match(docs, /Example/);
  assert.match(docs, /size\(80mm, 50mm\)/);
  const hints = await run('InlayHint', pf.uri, new vscode.Range(0, 0, 4, 0));
  assert(hints.some(item => item.position.line === 1 && JSON.stringify(item.label).includes('Length')));
  const colors = await run('DocumentColor', pf.uri);
  const swatch = colors.find(item => pf.getText(item.range) === '#12659A');
  assert(swatch && Math.round(255 * swatch.color.red) === 0x12);
  const choices = await run('ColorPresentation', new vscode.Color(0, 1, 0, 1),
    { uri: pf.uri, range: swatch.range });
  assert(choices.some(item => item.textEdit?.newText === '#00FF00' && item.textEdit.range.isEqual(swatch.range)));
  const renamed = await run('DocumentRename', pf.uri, at('fixtureWidth'), 'marginWidth');
  const helper = await workspace.openTextDocument(uri(folder, 'measure.pf'));
  for (const doc of [pf, helper]) {
    assert.equal(preview(doc, renamed.get(doc.uri)), doc.getText().replace('fixtureWidth', 'marginWidth'));
  }
  assert.equal(renamed.size, 2);

  write(folder, 'errors.pf', 'x = point(1deg, 2mm)\ny = point(1mm, 2deg)\nemit []\n');
  const errors = (await show(uri(folder, 'errors.pf'))).document;
  const diagnostics = () => languages.getDiagnostics(errors.uri).filter(d => d.source === 'prtm');
  await expectEventually('two independent unit errors', () => diagnostics().length === 2);
  const first = diagnostics().find(d => errors.getText(d.range) === '1deg');
  assert(first);
  const fixes = await run('CodeAction', errors.uri, first.range, 'quickfix', 8);
  assert(fixes.some(fix => fix.edit && preview(errors, fix.edit.get(errors.uri)) ===
    errors.getText().replace('1deg', '1mm')), 'No targeted unit correction');
  console.log('Outlines, workspace search, formatting, hover examples, type hints, colors, rename and quick fixes OK');

  const body = 'w = fixtureWidth()\nemit [frame(size(w, 12mm), [])]\n';
  write(folder, 'missing.pf', body);
  const missing = (await show(uri(folder, 'missing.pf'))).document;
  const unknown = () => languages.getDiagnostics(missing.uri).find(d => d.message.includes('fixtureWidth'));
  await expectEventually('unknown function', unknown);
  const additions = await run('CodeAction', missing.uri, unknown().range, 'quickfix', 8);
  assert(additions.some(a => a.edit && preview(missing, a.edit.get(missing.uri)) ===
    'from measure import fixtureWidth\n' + body), 'No local function import');

  const used = 'from measure import fixtureWidth\n';
  const direct = 'from std.layout.align import center\n';
  const drawing = 's = size(fixtureWidth(), 12mm)\ng = frame(s, [])\n' +
    'emit [frame(s, [center(g, point(0mm, 0mm), s)])]\n';
  write(folder, 'organize.pf', 'from std.layout.align import cover, center\n' + used + drawing);
  const imports = (await show(uri(folder, 'organize.pf'))).document;
  const unused = () => languages.getDiagnostics(imports.uri).find(d => d.message === 'Unused import cover');
  await expectEventually('unused import', unused);
  assert.equal(unused().severity, vscode.DiagnosticSeverity.Hint);
  const removal = await run('CodeAction', imports.uri, unused().range, 'quickfix', 8);
  assert(removal.some(a => a.edit && preview(imports, a.edit.get(imports.uri)) === direct + used + drawing));
  const organized = await run('CodeAction', imports.uri, unused().range, 'source.organizeImports', 8);
  assert(organized.some(a => a.edit && preview(imports, a.edit.get(imports.uri)) === used + direct + drawing));
  console.log('Automatic imports, unused import hints, removal and organization OK');
}

function published(dir, count) {
  const files = fs.readdirSync(dir, { recursive: true }).filter(name => name.endsWith('.pdf')).sort();
  assert.equal(files.length, count, 'Unexpected PDF count in ' + dir);
  return files.map(name => {
    const bytes = fs.readFileSync(path.join(dir, name));
    assert.equal(bytes.subarray(0, 5).toString(), '%PDF-');
    return [name, createHash('sha256').update(bytes).digest('hex')];
  });
}

const card = `input count: Int = 3
width = 30mm
stock = flat(size(width, 20mm))
dots = for i in range(count)
  fill(disk(point(3mm + i * 4mm, 3mm), 1mm), color.black())
emit card = [part(stock, front = dots)]`;

exports.run = async function () {
  const root = path.dirname(workspace.workspaceFile.fsPath);
  const [single, project] = workspace.workspaceFolders;
  const ext = vscode.extensions.getExtension('printarium.printarium');
  assert(ext, 'Packaged extension missing');
  assert.equal(path.relative(path.join(root, 'extensions'), path.dirname(ext.extensionPath)), '');
  const { icon, contributes } = ext.packageJSON;
  const logo = fs.readFileSync(path.join(ext.extensionPath, icon));
  assert.equal(logo.toString('ascii', 1, 4), 'PNG');
  assert.equal(logo.readUInt32BE(16), 256);
  assert.equal(logo.readUInt32BE(20), 256);
  const pf = contributes.languages.find(language => language.id === 'pf');
  for (const mode of ['light', 'dark']) {
    assert.match(fs.readFileSync(path.join(ext.extensionPath, pf.icon[mode]), 'utf8'), /<svg\b/);
  }

  write(single, 'single.pf', '');
  const editor = await show(uri(single, 'single.pf'));
  assert.equal(editor.document.languageId, 'pf');
  await expectEventually('automatic activation', () => ext.isActive);
  async function insert(target, name) {
    const doc = target.document;
    const { body } = require(path.join(ext.extensionPath, 'snippets', doc.languageId + '.json'))[name];
    const text = Array.isArray(body) ? body.join('\n') : body;
    assert(await target.insertSnippet(new vscode.SnippetString(text), doc.positionAt(doc.getText().length)));
    await commands.executeCommand('leaveSnippet');
    assert(await target.document.save());
  }
  await insert(editor, 'Flat part');
  const ids = await commands.getCommands(true);
  for (const id of ['build', 'buildWithRecord', 'check', 'plan', 'selectEntry', 'selectExport', 'selectView', 'openOutput', 'restartLanguageServer']) {
    assert(ids.includes('printarium.' + id), id);
  }
  assert.equal(await prtm('check'), true);
  assert.equal(await prtm('plan'), true);
  assert(!fs.existsSync(uri(single, 'build').fsPath));
  assert.equal(await prtm('build'), true);
  assert.equal(published(uri(single, 'build').fsPath, 1)[0][0], 'card.pdf');
  console.log('Single-file PF registration, planning and export OK');

  fs.mkdirSync(uri(single, 'batch').fsPath);
  write(single, 'batch/book.pf', 'from std.binding.saddle import impose as booklet\n' +
    'pages = repeat(frame(size(20mm, 30mm), []), 5)\n' +
    'emit reader = reverse(pages[1..])\nemit press = booklet(pages[1..])\n');
  await show(uri(single, 'batch/book.pf'));
  assert.equal(await prtm('build'), true);
  const pages = published(uri(single, 'batch/build').fsPath, 2);
  assert(pages.some(([file]) => path.basename(file) === 'reader.pdf'));
  console.log('Named groups, slices and bundled saddle module OK');

  const main = uri(project, 'Café proof.pf');
  const dependency = uri(project, 'shared.pf');
  const pm = uri(project, 'Printarium.pm');
  write(project, 'Printarium.pm',
    'entry Card "Café proof.pf"\nentry B "b.pf"\n  count = 2\nexport second from B.card\n');
  write(project, 'Café proof.pf', 'import shared as g\n' + card.replace('width = 30mm', 'width = g.width()'));
  write(project, 'shared.pf', '');
  await insert(await show(dependency), 'PF module');
  write(project, 'b.pf', card);
  const entry = await show(main);
  const start = entry.document.getText().indexOf('width()');
  const symbol = entry.document.positionAt(start + 1);
  const hover = async () => {
    const items = await commands.executeCommand('vscode.executeHoverProvider', main, symbol);
    return items.some(item => item.contents.some(content => (content.value ?? content).includes('Length')));
  };
  await expectEventually('typed hover', hover);
  const completions = await commands.executeCommand('vscode.executeCompletionItemProvider', main,
    entry.document.positionAt(start), '.');
  assert(completions.items.some(item => item.label === 'width'));
  const definitions = await commands.executeCommand('vscode.executeDefinitionProvider', main, symbol);
  const definition = definitions.find(loc => (loc.targetUri ?? loc.uri).toString() === dependency.toString());
  assert(definition);
  await prtm('restartLanguageServer');
  await expectEventually('hover after server restart', hover);
  await expectToken(entry.document, 'front', 'parameter');
  await expectToken(entry.document, 'g', 'namespace');
  const args = entry.document.positionAt(entry.document.getText().indexOf('front = dots'));
  const hint = await commands.executeCommand('vscode.executeSignatureHelpProvider', main, args);
  assert.match(hint.signatures[hint.activeSignature].label, /^part\(.*front: \[Layer\]/);
  assert.equal(hint.activeParameter, 1);
  await acceptCompletion(single, 'type.pf', 'input w: ', 'Le', 'Length');
  await acceptCompletion(single, 'module.pf', 'import std.layout.', 'ali', 'align');
  await acceptCompletion(single, 'member.pf', 'from std.layout.align import ', 'cen', 'center');
  await acceptCompletion(single, 'first.pf', 'x = ', 'fla', 'flat(size)', '', ['size']);
  await acceptCompletion(single, 'nested.pf', 's = size(3mm, 2mm)\nx = point(s', '.', '.h', ')');
  await acceptCompletion(single, 'arg.pf', 'stock = flat(size(3mm, 2mm))\nemit [part(stock, ',
    'fr', 'front = ', ')]');
  await acceptCompletion(single, 'call.pf', 'layer = draw.', 'fi', 'fill(region, color)', '', ['region', 'color']);
  write(single, 'pairs.pf', 'emit card = [part]');
  const pairs = await show(uri(single, 'pairs.pf'));
  const end = pairs.document.positionAt('emit card = [part'.length);
  pairs.selection = new vscode.Selection(end, end);
  for (const text of ['(', 'stock', '\n']) await commands.executeCommand('type', { text });
  assert.equal(pairs.document.getText().replaceAll('\r\n', '\n'), 'emit card = [part(stock\n  \n)]');
  await commands.executeCommand('workbench.action.revertAndCloseActiveEditor');
  console.log('PF completion, snippet expansion, paired indentation and signature help OK');

  const config = await show(pm);
  assert.equal(config.document.languageId, 'pm');
  await insert(config, 'PDF export');
  assert.match(config.document.getText(), /export cards from Card\.card/);
  await expectToken(config.document, 'Card', 'namespace');
  for (const [text, expected] of [['pdf', 'x4'], ['group', 'item']]) {
    const pos = config.document.positionAt(config.document.getText().indexOf(text));
    const values = await commands.executeCommand('vscode.executeCompletionItemProvider', pm, pos);
    assert(values.items.some(item => item.label === expected), expected);
  }
  const binding = config.document.positionAt(config.document.getText().indexOf('count') + 1);
  const links = await commands.executeCommand('vscode.executeDefinitionProvider', pm, binding);
  assert(links.some(link => (link.targetUri ?? link.uri).toString() === uri(project, 'b.pf').toString()));
  await prtm('selectEntry', 'Card');
  await prtm('selectExport', 'cards');
  assert.equal(await prtm('plan'), true);
  assert(!fs.existsSync(path.join(project.uri.fsPath, 'review')));
  assert.equal(await prtm('build'), true);
  const proof = await prtm('openOutput');
  assert.equal(fs.readFileSync(path.join(proof.fsPath, 'cards-001.png')).subarray(1, 4).toString(), 'PNG');
  await show(pm);
  await prtm('selectExport', null);
  await prtm('selectView', 'tool');
  const module = await show(dependency);
  const diagnostics = () => languages.getDiagnostics(main).filter(item => item.source === 'prtm');
  const nameRange = definition.targetRange ?? definition.range;
  assert.equal(module.document.getText(nameRange), 'width');
  const rename = name => module.edit(edit => edit.replace(nameRange, name));
  assert(await rename('depth'));
  await expectEventually('unsaved cross-module diagnostic',
    () => diagnostics().some(d => d.range.start.line === symbol.line));
  assert(await rename('width'));
  await expectEventually('diagnostic removal', () => diagnostics().length === 0);
  await module.document.save();
  console.log('LSP hover, completion, definition, restart and incremental diagnostics OK');

  // Selection survives switching from an entry to a shared module.
  assert.equal(await prtm('check'), true);
  assert.equal(await prtm('build'), true);
  const folder = await prtm('openOutput');
  assert(folder.fsPath.startsWith(path.join(project.uri.fsPath, 'review', 'tool')));
  const selected = published(folder.fsPath, 1);
  assert(!fs.existsSync(path.join(project.uri.fsPath, 'build')));
  await show(dependency);
  assert(await rename('depth'));
  assert(await module.document.save());
  assert.equal(await prtm('check'), false);
  assert.equal(await prtm('build'), false);
  assert.deepEqual(published(folder.fsPath, 1), selected);
  assert(await rename('width'));
  assert(await module.document.save());
  console.log('Failed check and build preserved the previous review');
  await prtm('selectEntry', null);
  await prtm('selectView', null);
  assert.equal(await prtm('build'), true);
  published(path.join(project.uri.fsPath, 'build'), 2);
  console.log('PM completion, definition, export proof, tool view and selected files OK');
  await checkLanguageTools(single);
  fs.writeFileSync(path.join(root, 'passed.json'), JSON.stringify({
    vscode: vscode.version, extension: ext.id, version: ext.packageJSON.version,
  }));
};
