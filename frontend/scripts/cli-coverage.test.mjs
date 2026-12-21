// Run with node --test frontend/scripts/cli-coverage.test.mjs from the workspace.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const frontend = fileURLToPath(new URL('../', import.meta.url));
const repo = path.resolve(frontend, '..');

// These messages depend on the running window or a deliberate UI approval.
// Adding a new exception requires a reason here and in docs/cli-coverage.md.
const desktop = new Map([
  ['design_request', 'Tauri transport for the methods checked below'],
  ['file_dialog', 'Native file or directory picker'],
  ['workbench_state', 'Close confirmation, appearance and locale of the running window'],
  ['studio_save', 'Save picker and bytes from the Studio canvas'],
  ['view.publish', 'Callback with the requested pixels from the active viewport'],
  ['agent.proposals', 'Pending proposals for the desktop reviewer'],
  ['agent.approve', 'Approval by the desktop reviewer'],
  ['agent.reject', 'Rejection by the desktop reviewer'],
]);

function uiRequests() {
  const config = ts.readConfigFile(path.join(frontend, 'tsconfig.json'), ts.sys.readFile);
  const { options, fileNames } = ts.parseJsonConfigFileContent(config.config, ts.sys, frontend);
  const program = ts.createProgram(fileNames, options);
  const checker = program.getTypeChecker();
  const calls = [];
  for (const file of fileNames) {
    const visit = (node) => {
      if (ts.isCallExpression(node)) calls.push(node);
      ts.forEachChild(node, visit);
    };
    visit(program.getSourceFile(file));
  }

  function location(node) {
    const file = node.getSourceFile();
    const { line } = file.getLineAndCharacterOfPosition(node.getStart());
    return path.relative(frontend, file.fileName) + ':' + (line + 1);
  }

  // Resolve concrete method names including conditional expressions, typed
  // mode unions, and local forwarding functions such as mutate() and change().
  function strings(node) {
    if (ts.isStringLiteralLike(node)) return [node.text];
    if (ts.isConditionalExpression(node))
      return [...strings(node.whenTrue), ...strings(node.whenFalse)];
    if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.PlusToken) {
      const suffix = strings(node.right);
      return strings(node.left).flatMap((prefix) => suffix.map((s) => prefix + s));
    }
    const type = checker.getTypeAtLocation(node);
    const alternatives = type.isUnion() ? type.types : [type];
    if (alternatives.every((t) => t.isStringLiteral())) return alternatives.map((t) => t.value);
    const param = checker.getSymbolAtLocation(node)?.valueDeclaration;
    if (param && ts.isParameter(param)) {
      const fn = param.parent;
      if (ts.isFunctionDeclaration(fn) && fn.name) {
        const target = checker.getSymbolAtLocation(fn.name);
        const args = calls
          .filter((call) => checker.getSymbolAtLocation(call.expression) === target)
          .map((call) => call.arguments[fn.parameters.indexOf(param)]);
        if (args.length) return args.flatMap(strings);
      }
      // The approval action name is supplied by a literal list of buttons.
      if (ts.isArrowFunction(fn) && ts.isCallExpression(fn.parent)) {
        const callee = fn.parent.expression;
        if (
          ts.isPropertyAccessExpression(callee) &&
          callee.name.text === 'map' &&
          ts.isArrayLiteralExpression(callee.expression)
        ) {
          return callee.expression.elements.flatMap(strings);
        }
      }
    }
    assert.fail('Unresolved UI method at ' + location(node) + ' — ' + node.getText());
  }

  const requests = new Map();
  for (const call of calls) {
    const symbol = checker.getSymbolAtLocation(call.expression);
    const target = symbol?.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
    const name = target?.name;
    if (name !== 'request' && name !== 'invoke') continue;
    const declaration = target.valueDeclaration?.getSourceFile().fileName;
    if (
      name === 'request' &&
      (!declaration || path.resolve(declaration) !== path.join(frontend, 'src', 'bridge.ts'))
    )
      continue;
    for (const method of strings(call.arguments[0])) {
      // The classes tab opens the rule editor directly, without a board command.
      if (
        method === 'board.classes' &&
        path.basename(call.getSourceFile().fileName) === 'Engineering.tsx' &&
        ts.isBinaryExpression(call.arguments[0])
      )
        continue;
      if (name === 'invoke') assert.ok(desktop.has(method), 'Unclassified desktop IPC ' + method);
      const entry = requests.get(method) ?? { source: location(call), fields: new Set() };
      const params = call.arguments[1];
      if (params && !desktop.has(method)) {
        const type = checker.getTypeAtLocation(params);
        for (const field of checker.getPropertiesOfType(type)) entry.fields.add(field.name);
      }
      requests.set(method, entry);
    }
  }
  return requests;
}

const requests = uiRequests();

test('Resolve UI requests and classify private desktop messages', (t) => {
  for (const name of desktop.keys()) assert.ok(requests.has(name), 'Stale exception ' + name);
  for (const name of ['document.save_as', 'board.tune', 'library.asset_rename', 'sheet.bom'])
    assert.ok(requests.has(name), 'Missing dynamic UI request ' + name);
  t.diagnostic(
    requests.size - desktop.size + ' UI methods and ' + desktop.size + ' desktop messages',
  );
});

test('Every public UI request has a command in the built CLI', (t) => {
  if (process.env.PCBC_SKIP_BUILD !== '1')
    execFileSync('cargo', ['build', '-p', 'pcb-cli', '--bin', 'pcb'], {
      cwd: repo,
      env: { ...process.env, CARGO_INCREMENTAL: '0' },
      stdio: 'inherit',
    });
  const binary = process.env.PCBC_TEST_BINARY || path.resolve(
    repo,
    process.env.CARGO_TARGET_DIR || 'target',
    'debug',
    process.platform === 'win32' ? 'pcb.exe' : 'pcb',
  );
  const run = (...args) => execFileSync(binary, args, { encoding: 'utf8' });
  const entries = JSON.parse(run('commands', '--json'));
  assert.deepEqual(JSON.parse(run('design', '--list')), entries);
  const commands = new Map(entries.map((entry) => [entry.method, entry]));
  assert.equal(commands.size, entries.length, 'Duplicate CLI methods');
  assert.ok(
    commands.get('project.create')?.params.includes('path'),
    'Missing project.create --path',
  );
  for (const name of desktop.keys())
    assert.ok(!commands.has(name), 'Private desktop message exposed by CLI ' + name);
  const missing = [];
  for (const [name, { source, fields }] of requests) {
    if (desktop.has(name)) continue;
    const command = commands.get(name);
    if (!command || !command.headless) missing.push([source, name]);
    else {
      for (const key of fields) {
        if (!command.params.includes(key)) missing.push([source, name, key]);
      }
    }
  }
  assert.deepEqual(missing, [], 'UI methods or fields absent from pcb commands --json');
  t.diagnostic(commands.size + ' CLI methods discovered');
  for (const command of entries) {
    const { method, params } = command;
    assert.deepEqual(JSON.parse(run('commands', method, '--json')), command, method);
    const [domain, action] = method.split('.');
    // Compatibility names such as library.assets/list only use dotted syntax.
    if (action.includes('/')) {
      assert.ok(commands.has(command.alias_of), method);
      continue;
    }
    const help = run(domain, action.replaceAll('_', '-'), '--help');
    const flags = new Set(help.match(/--[a-z][a-z0-9-]*/g));
    assert.ok(flags.has('--params'), method + ' missing --params');
    for (const field of params) {
      const flag = '--' + (field === 'params' ? 'arguments' : field.replaceAll('_', '-'));
      assert.ok(flags.has(flag), method + ' missing ' + flag);
    }
  }
});
