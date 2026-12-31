const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const onig = require('vscode-oniguruma');
const { Registry, parseRawGrammar } = require('vscode-textmate');
const { languages, grammars, snippets } = require('../package.json').contributes;

const resource = file => path.resolve(__dirname, '..', file);

test('PF and PM tokens use the registered TextMate grammar and Oniguruma', async t => {
  const { scopeName } = grammars.find(g => g.language === 'pf');
  assert.equal(scopeName, 'source.pf');
  await onig.loadWASM(readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm')));
  const registry = new Registry({
    onigLib: Promise.resolve(onig),
    loadGrammar: async scope => {
      const { path: file } = grammars.find(g => g.scopeName === scope);
      return parseRawGrammar(readFileSync(resource(file), 'utf8'), file);
    },
  });
  t.after(() => registry.dispose());
  const grammar = await registry.loadGrammar(scopeName);
  let stack;
  function check(line, expected) {
    const { tokens, ruleStack } = grammar.tokenizeLine(line, stack);
    stack = ruleStack;
    for (const [text, scope] of Object.entries(expected)) {
      const token = tokens.find(t => line.slice(t.startIndex, t.endIndex) === text);
      assert.equal(token?.scopes.at(-1), scope + '.pf', text + ' in ' + line);
    }
  }
  check('import tools.drawing as g, geometry', {
    import: 'keyword.control', as: 'keyword.control', g: 'entity.name.namespace',
    tools: 'entity.name.namespace', drawing: 'entity.name.namespace', geometry: 'entity.name.namespace',
    '.': 'punctuation.accessor', ',': 'punctuation.separator',
  });
  check('from ..carton import ornament as motif', {
    from: 'keyword.control', '..': 'punctuation.accessor', import: 'keyword.control',
    ornament: 'entity.name.namespace', motif: 'entity.name.namespace',
  });
  check('from std.layout.align import (', {
    from: 'keyword.control', std: 'entity.name.namespace', '(': 'punctuation.section',
  });
  check('  fit as scale, // label', {
    fit: 'entity.name.namespace', as: 'keyword.control', scale: 'entity.name.namespace',
    '// label': 'comment.line.double-slash',
  });
  check('  center,', { center: 'entity.name.namespace' });
  check(')', { ')': 'punctuation.section' });
  check('from .. import geometry // (', { geometry: 'entity.name.namespace' });
  check('use = 1', { use: 'variable.other.readwrite' });
  check('from geometry import (', { import: 'keyword.control' });
  check('x = 1', { x: 'variable.other.readwrite' });
  assert.equal(stack.depth, 1, 'An incomplete import must not consume a new declaration');
  check('input rows: Int = 4', { input: 'storage.type.variable', rows: 'variable.parameter' });
  check('type Maybe[A] = some(A) | none', {
    type: 'storage.type', Maybe: 'entity.name.type', A: 'entity.name.type.parameter',
    some: 'variable.other.enummember', none: 'variable.other.enummember', '|': 'keyword.operator',
  });
  check('value[A](x: Maybe[A], fallback: A): A =', {
    value: 'entity.name.function', x: 'variable.parameter', fallback: 'variable.parameter',
    Maybe: 'entity.name.type', A: 'entity.name.type.parameter',
  });
  check('cells(xs: [grid.Cell[Tile]]): [Placement] = []', {
    grid: 'entity.name.namespace', Cell: 'entity.name.type', Tile: 'storage.type', Placement: 'storage.type',
  });
  check('  match x', { match: 'keyword.control' });
  check('    some(y) => y', { '=>': 'keyword.operator' });
  check('widths = for i in -2..rows', {
    for: 'keyword.control', in: 'keyword.control', '..': 'keyword.operator',
  });
  check('width = fold total = 0mm for w in widths', { fold: 'keyword.control' });
  check('require width > 0mm and not false, "Width"', {
    require: 'keyword.control', and: 'keyword.operator', not: 'keyword.operator',
  });
  check('item = part(stock, front = [fill(region, color.black())])', {
    part: 'support.function', fill: 'support.function', black: 'support.function', front: 'variable.parameter',
  });
  check('item = part(stock', { part: 'support.function' });
  check('  reverse = [], checks = [])', { reverse: 'variable.parameter', checks: 'variable.parameter' });
  check('same = (a == b)', { a: 'variable.other.readwrite', '==': 'keyword.operator' });
  check('area = g.rect(0mm, 0mm, w, h)', { g: 'entity.name.namespace', rect: 'entity.name.function' });
  check('ink = black', { black: 'variable.other.readwrite' });
  check('paint = draw.fill', { draw: 'support.module', fill: 'support.function' });
  check('stock = form.fold([panel])', { form: 'support.module', fold: 'support.function' });
  check('join(a: Text, b: Text): Seam = hinge(a, b, -9E+1deg)', {
    join: 'entity.name.function', Text: 'storage.type', Seam: 'storage.type',
    '-': 'keyword.operator', '9E+1': 'constant.numeric', deg: 'keyword.other.unit.angle',
  });
  check('ink = draw.bleed(draw.fill(shape, color.black()))', {
    draw: 'support.module', bleed: 'support.function', color: 'support.module', black: 'support.function',
  });
  check('side = card.width(p.x + 1.25e-2mm) >= 4pt or true', {
    card: 'entity.name.namespace', width: 'entity.name.function', x: 'variable.other.property',
    '1.25e-2': 'constant.numeric', mm: 'keyword.other.unit.length', pt: 'keyword.other.unit.length',
    '>=': 'keyword.operator', or: 'keyword.operator', true: 'constant.language.boolean',
  });
  check(String.raw`"ink//paper\n\"\q" // 90deg`, {
    'ink//paper': 'string.quoted.double', '\\n': 'constant.character.escape',
    '\\"': 'constant.character.escape', '\\q': 'invalid.illegal.escape',
    '// 90deg': 'comment.line.double-slash',
  });
  check('"unfinished', { unfinished: 'string.quoted.double' });
  check('x = draw.fill("unfinished // 1mm', { 'unfinished // 1mm': 'string.quoted.double' });
  check('emit body = reverse(art.pages("book.typ")[1..])', {
    emit: 'keyword.control', body: 'entity.name.tag', reverse: 'support.function',
    art: 'support.module', pages: 'support.function', '..': 'keyword.operator',
  });
  check('emit [item2mm]', { emit: 'keyword.control', item2mm: 'variable.other.readwrite' });
  assert.equal(stack.depth, 1, 'An incomplete call must not consume the next declaration');
  const pm = await registry.loadGrammar(grammars.find(g => g.language === 'pm').scopeName);
  function checkPM(line, expected) {
    const tags = Object.fromEntries(pm.tokenizeLine(line).tokens.map(token => [
      line.slice(token.startIndex, token.endIndex), token.scopes.at(-1),
    ]));
    for (const [text, scope] of Object.entries(expected)) assert.equal(tags[text], scope, line);
  }
  checkPM('export cards-front from Main.cards', {
    export: 'keyword.control.pm', 'cards-front': 'entity.name.label.pm', Main: 'entity.name.namespace.pm',
    from: 'keyword.control.pm', '.': 'punctuation.accessor.pm', cards: 'entity.name.tag.pm',
  });
  checkPM('entry pdf "card.pf"', { pdf: 'entity.name.namespace.pm' });
  checkPM('export result from pdf.art', { pdf: 'entity.name.namespace.pm', art: 'entity.name.tag.pm' });
  checkPM('  format = "title"', { format: 'variable.parameter.pm' });
  checkPM('  take art masks', {
    take: 'variable.other.property.pm', art: 'constant.language.pm', masks: 'constant.language.pm',
  });
  checkPM('  format mask-pdf', {
    format: 'variable.other.property.pm', 'mask-pdf': 'constant.language.pm',
  });
  checkPM('  margin 3mm // job', {
    margin: 'variable.other.property.pm', mm: 'keyword.other.unit.length.pf',
    '// job': 'comment.line.double-slash.pf',
  });
  checkPM('  map plate process "PlateMaking.Cutting" colorant "Default"', {
    map: 'variable.other.property.pm', process: 'variable.other.property.pm',
    'PlateMaking.Cutting': 'string.quoted.double.pf', colorant: 'variable.other.property.pm',
    Default: 'string.quoted.double.pf',
  });
  assert(languages.some(l => l.id === 'pm' && l.filenames.includes('Printarium.pm')));

});

test('PF editing rules respect dimensions, strings and comments', () => {
  const language = languages.find(item => item.id === 'pf');
  assert(language.extensions.includes('.pf'));
  const config = require(resource(language.configuration));
  assert.equal(config.comments.lineComment, '//');
  const words = new RegExp(config.wordPattern, 'g');
  assert.deepEqual('width_2 - 1.5e-3mm + 90deg'.match(words), ['width_2', '1.5e-3mm', '90deg']);
  const increase = new RegExp(config.indentationRules.increaseIndentPattern);
  for (const line of ['from std.layout.align import (', 'faces = [ // panel', 'f(): Int =', '  if full', '  else', '  some(x) =>',
    'emit for i in range(2)', 'emit if ready', 'emit card = [part(stock', '  part(flat(s)',
    'body = part(form.fold(faces, joints = joints),', 'x = f(")") + g("//", // comment',
    '  match item', '  pairs = for i in range(2)', '  fold n = 0 for x in xs']) {
    assert.match(line, increase);
  }
  for (const line of ['s = "if" // [', '  // if x', 's = "x = for"', 'x = f(0)',
    'x = part(flat(s))', 'x = form.fold([panel])', 's = "f(" // [', 'x = f("[")', 'x = a ==']) {
    assert.doesNotMatch(line, increase);
  }
  const decrease = new RegExp(config.indentationRules.decreaseIndentPattern);
  assert.match('  ])', decrease);
  assert.match('  else', decrease);
  const pm = require(resource(languages.find(item => item.id === 'pm').configuration));
  assert.match('export cards from Main.cards', new RegExp(pm.indentationRules.increaseIndentPattern));
  assert.doesNotMatch('entry Card "card.pf"', new RegExp(pm.indentationRules.increaseIndentPattern));
  assert.doesNotMatch('  inputs [', new RegExp(pm.indentationRules.increaseIndentPattern));
  assert.match('  export cards from Main.cards', new RegExp(pm.indentationRules.decreaseIndentPattern));
  assert.doesNotMatch('  export = 4', new RegExp(pm.indentationRules.decreaseIndentPattern));
  for (const language of [config, pm]) {
    for (const pair of language.autoClosingPairs) assert.deepEqual(pair.notIn, ['string', 'comment']);
    assert(language.autoCloseBefore.includes(','));
    assert(language.autoCloseBefore.includes(']'));
  }
});

test('registered snippets cover PF modules and PM delivery rules', () => {
  const items = require(resource(snippets.find(item => item.language === 'pf').path));
  const bodies = new Map();
  for (const { prefix, body } of Object.values(items)) {
    assert(!bodies.has(prefix), prefix);
    bodies.set(prefix, Array.isArray(body) ? body.join('\n') : body);
    assert.match(bodies.get(prefix), /\$0/);
  }
  assert.match(bodies.get('pfpart'), /^stock = flat\([\s\S]*emit .* = \[part\(/);
  assert.match(bodies.get('pfmodule'), /^\$\{1:width\}\(\): .* = /);
  assert.doesNotMatch(bodies.get('pfmodule'), /\bemit\b/);
  assert.match(bodies.get('pffn'), /\): .* =\n  /);
  assert.match(bodies.get('pfinput'), /^input /);
  assert.match(bodies.get('pfimport'), /^import .*std\.layout\.align.* as /);
  assert.match(bodies.get('pffrom'), /^from .*std\.layout\.align.* import /);
  assert.match(bodies.get('pfif'), /^if .*\n  .*\nelse\n  /);
  assert.match(bodies.get('pfchoice'), /^type .* = .* \| /);
  assert.match(bodies.get('pfemit'), /^emit .* = /);
  assert.match(bodies.get('pffor'), /^for /);
  assert.match(bodies.get('pffold'), /^fold /);
  assert.match(bodies.get('pfmatch'), /^match /);
  assert.match(bodies.get('pfpages'), /art\.pages\(/);
  assert.match(bodies.get('pfsaddle'), /^from std\.binding import saddle/);
  assert.match(bodies.get('pfjoin'), /^crease\(/);
  const pm = require(resource(snippets.find(item => item.language === 'pm').path));
  assert.match(pm.Entry.body, /^entry /);
  assert.match(pm['Entry with input'].body.join('\n'), /^entry .*\n  .* = /);
  assert.match(pm['PDF export'].body.join('\n'), /^export .* from .*\n  take .*\n  format pdf\n  files /);
  assert.match(pm['PDF/X-4'].body, /^format x4 /);
  assert.match(pm['Mark mapping'].body, /^map .* layer /);
});
