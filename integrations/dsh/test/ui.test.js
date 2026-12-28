import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

test('the browser module registers a Memory conversation view', () => {
  let bundle;
  runInNewContext(readFileSync(new URL('../ui.js', import.meta.url), 'utf8'), {
    window: { __ModuleLoader__: { load: (value) => { bundle = value; } } },
  });
  assert.equal(bundle.id, 'memst-dsh');
  const client = bundle.factory(() => ({ createElement: () => ({}) }));
  assert.deepEqual(Array.from(client.inject), ['slots']);
  let registration;
  client.apply({
    slots: {
      inject: (name, callback) => callback(),
      register: (options, component) => { registration = { options, component }; },
    },
  });
  assert.equal(registration.options.name, 'conversation.view');
  assert.equal(registration.options.id, 'memory');
  assert.equal(registration.options.label, 'Memory');
  assert.equal(registration.component, client.MemoryView);
});
