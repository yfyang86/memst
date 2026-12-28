// The plugin, driven by a stand-in for dsh, against the real memst program.
//
//   MEMST_BIN=target/debug/memst node --test integrations/dsh/test/*.test.js

import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable } from 'node:stream';
import { test } from 'node:test';
import { covered, createPlugin, hostMessages, insideMemory, KIND, settingsFrom } from '../index.js';

const BIN = process.env.MEMST_BIN ?? 'memst';

/** A session log with a surface, as much of dsh's as the plugin touches. */
function fakeSession(id) {
  const events = [];
  let nodes = [];
  const listeners = [];
  const session = {
    id,
    header: { cwd: process.cwd() },
    surface: {
      get nodes() {
        return nodes;
      },
    },
    snapshotEvents: () => events,
    deriveMessages: () => nodes.map((seq) => (events[seq].type === 'user/message' ? events[seq].data : events[seq].data.message)),
    append(type, data, options = {}) {
      const event = { type, seq: events.length, data };
      events.push(event);
      const isMessage = ['user/message', 'assistant/message', 'tool/result', 'system/message'].includes(type);
      if (isMessage && options.surfaceOp?.op === 'replace') {
        if (type === 'tool/result') {
          const original = events[options.surfaceOp.startSeq].data.message;
          assert.equal(data.message.id, original.id, 'a tool result replacement keeps its id');
          assert.deepEqual(data.message.source, original.source, 'a tool result replacement keeps its source');
        }
        const from = nodes.indexOf(options.surfaceOp.startSeq);
        const to = nodes.indexOf(options.surfaceOp.endSeq);
        assert.ok(from >= 0 && to >= from, 'a replacement names a span that is on the surface');
        nodes = [...nodes.slice(0, from), event.seq, ...nodes.slice(to + 1)];
      } else if (isMessage) nodes.push(event.seq);
      for (const listener of listeners) listener(session, event);
      return event;
    },
  };
  return { session, events, listeners };
}

function fakeDsh(store, more = {}, previous) {
  const handlers = new Map();
  const tools = new Map();
  const commands = new Map();
  const webRoutes = new Map();
  const sections = [];
  let session;
  let attached = true;
  const ctx = {
    on: (event, handler) => handlers.set(event, handler),
    sessions: { get: (id) => (attached && session?.id === id ? session : undefined) },
    tools: { register: (definition) => tools.set(definition.name, definition) },
    systemPrompt: { section: (section) => sections.push(section) },
    inject: (services, callback) => {
      if (services.includes('commands')) callback({ commands: { register: (command) => commands.set(command.name, command) } });
      if (services.includes('webServer')) callback({
        webServer: { register: (route) => { webRoutes.set(route.path, route); return () => webRoutes.delete(route.path); } },
        effect: (attach) => attach(),
      });
    },
  };
  const settings = { ...settingsFrom({}, { MEMST_BIN: BIN, MEMST_STORE: store, MEMST_OWNER: 'alice' }), ...more };
  createPlugin(settings)(ctx);
  const made = previous ?? fakeSession('session-' + Math.random().toString(36).slice(2, 10));
  session = made.session;
  const events = made.events;
  const listeners = made.listeners;
  listeners.push((s, event) => handlers.get('session/event')?.(s, event));
  const agent = { session };
  let n = 0;
  const id = () => `msg-${++n}`;
  const host = {
    session,
    events,
    listeners,
    tools,
    commands,
    sections,
    handlers,
    detach() { attached = false; },
    async api(path, method = 'GET', input) {
      const route = webRoutes.get(new URL(path, 'http://localhost').pathname);
      assert.ok(route, `route exists: ${path}`);
      const req = Readable.from(input === undefined ? [] : [JSON.stringify(input)]);
      req.method = method;
      req.url = path;
      req.headers = { 'sec-fetch-site': 'same-origin', 'x-memst-dsh': '1' };
      req.socket = { remoteAddress: '127.0.0.1' };
      const response = { status: 0, body: undefined };
      const res = {
        writeHead(status) { response.status = status; },
        end(text) { response.body = JSON.parse(text); },
      };
      await route.handler(req, res);
      return response;
    },
    /** One step: the hooks run, then what entered is written to the log, as dsh does. */
    async step(entering = []) {
      const decision = await handlers.get('agent/pre-step').call({ agent }, { agent, messages: entering }, async () => ({ kind: 'enter', messages: entering }));
      for (const message of decision.messages) session.append('user/message', message);
      return decision;
    },
    user: (text) => ({ id: id(), role: 'user', content: [{ type: 'text', text }], source: { kind: 'user' } }),
    hostNote: (text) => ({ id: id(), role: 'user', content: [{ type: 'text', text }], source: { kind: 'runtime-context', form: 'snapshot' } }),
    assistant(text, calls = [], usage) {
      const content = [...(text ? [{ type: 'text', text }] : []), ...calls.map((call) => ({ type: 'tool-call', ...call }))];
      session.append('assistant/message', { message: { id: id(), role: 'assistant', content, source: { kind: 'model' } }, usage });
    },
    result: (callId, text) => session.append('tool/result', { message: { id: id(), role: 'tool', toolCallId: callId, content: [{ type: 'text', text }], source: { kind: 'tool', callId } } }),
    run: async (name, args) => (await tools.get(name).execute(args, { agent, name, arguments: args })).text,
    shown: () => session.deriveMessages().map((m) => (m.source?.kind === KIND ? `[${m.source.form}] ` : '') + m.content.map((b) => b.text ?? `call:${b.name}`).join(' ')),
  };
  return host;
}

test('memory: the tools, the index at the first step, and a later session that recalls', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const first = fakeDsh(store);
  assert.deepEqual([...first.tools.keys()].sort(), ['context_fold', 'memory_as_of', 'memory_forget', 'memory_get', 'memory_history', 'memory_read', 'memory_search', 'memory_update', 'memory_write']);
  assert.match(first.sections[0].text(), /# Memory[\s\S]*# A long session/);
  const entered = await first.step([first.user('Our deploys go out on Tuesdays.')]);
  assert.equal(entered.messages.length, 2);
  assert.match(entered.messages[1].content[0].text, /^<memory_index>[\s\S]*0 note\(s\)\./);
  assert.match(await first.run('memory_write', { content: 'Deploys go out on Tuesdays.' }), /Stored/);
  first.assistant('Noted.');
  first.session.append('turn/end', { turn: 1 });
  // The index is shown once in a session.
  assert.equal((await first.step([first.user('Thanks.')])).messages.length, 1);

  const second = fakeDsh(store);
  const again = await second.step([second.user('When do deploys go out?')]);
  assert.match(again.messages[1].content[0].text, /Deploys go out on Tuesdays\./);
  assert.match(await second.run('memory_search', { query: 'deploys Tuesdays', scope: 'transcripts' }), /Our deploys go out on Tuesdays\./);
  await assert.rejects(second.run('memory_get', { id: 'nope' }));

  const reader = fakeDsh(store, { readOnly: true, fold: false });
  assert.deepEqual([...reader.tools.keys()].sort(), ['memory_as_of', 'memory_get', 'memory_history', 'memory_read', 'memory_search']);
  assert.match((await second.commands.get('memory').handler({ rawInput: 'notes', agent: { session: second.session } })).text, /Tuesdays/);
});

test('a finished stretch is folded into the session log, around what dsh manages, and read back', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const dsh = fakeDsh(store);
  await dsh.step([dsh.user('Why does the nightly export fail?'), dsh.hostNote('<system-reminder>cwd: /work</system-reminder>')]);
  dsh.assistant("I'll look.", [{ id: 'c1', name: 'bash', arguments: '{"command":"tail export.log"}' }]);
  dsh.result('c1', 'ERROR connection refused to db-replica-7:5432');
  await dsh.step();
  dsh.assistant('The export cannot reach db-replica-7 on port 5432.');
  dsh.session.append('turn/end', { turn: 1 });
  await dsh.step([dsh.user('Was the replica moved?')]);
  dsh.assistant('', [{ id: 'c2', name: 'read', arguments: '{"file_path":"infra/hosts.yml"}' }]);
  dsh.result('c2', 'replica: db-replica-9\nport: 6432');
  await dsh.step();
  dsh.assistant('Yes. It is db-replica-9 on port 6432 now.');
  dsh.session.append('turn/end', { turn: 2 });
  await dsh.step([dsh.user('Fold the finished work, then fix the export config.')]);

  // What dsh manages, and the index, are not archived as part of the conversation.
  const found = (await dsh.run('context_fold', { action: 'find' })).split('\n');
  assert.equal(found.length, 7);
  assert.match(found[0], /^m000001  user .*Why does the nightly export fail/);
  assert.match(found[1], /^m000002\.\.m000003  assistant/);

  dsh.assistant('', [{ id: 'c3', name: 'context_fold', arguments: '{}' }]);
  const replaced = await dsh.run('context_fold', { action: 'replace', changes: [{ start_id: 'm000001', end_id: 'm000008', text: 'The nightly export failed: its config names db-replica-7:5432; the replica is now db-replica-9:6432 (infra/hosts.yml).' }] });
  assert.match(replaced, /Replaced m000001\.\.m000008 .* with f000001/);
  dsh.result('c3', replaced);
  const before = dsh.shown().length;
  await dsh.step(); // the fold is written to the log at the next step
  const shown = dsh.shown();
  assert.equal(shown.length, before - 7 + 1);
  // The short first prompt, ahead of dsh's own note, is left; the note and the index stay; the summary follows.
  assert.match(shown[0], /^Why does the nightly export fail\?$/);
  assert.match(shown[1], /^<system-reminder>cwd/);
  assert.match(shown[2], /^\[index\]/);
  assert.match(shown[3], /^\[fold\] <memst_fold id="f000001" messages="8"[\s\S]*db-replica-9:6432[\s\S]*recover f000001/);
  assert.match(shown[4], /^Fold the finished work/);
  // dsh's log still has every event; only the surface changed.
  assert.ok(dsh.events.some((event) => event.type === 'tool/result' && /connection refused/.test(event.data.message.content[0].text)));

  // The archive sees the fold where the messages were, and reads them back.
  assert.match((await dsh.run('context_fold', { action: 'find' })).split('\n')[0], /^f000001  summary/);
  const originals = await dsh.run('context_fold', { action: 'recover', id: 'f000001' });
  assert.match(originals, /Why does the nightly export fail\?[\s\S]*tail export\.log[\s\S]*connection refused to db-replica-7:5432[\s\S]*replica: db-replica-9/);

  // A later fold takes the first one in, and replaces it in the log.
  dsh.assistant('Fixed: export.yml points at db-replica-9:6432.');
  dsh.session.append('turn/end', { turn: 3 });
  await dsh.step([dsh.user('Good. Next, the billing report.')]);
  const hits = (await dsh.run('context_fold', { action: 'find' })).split('\n');
  const last = hits[hits.length - 2].split(/\s+/)[0].split('..').pop();
  await dsh.run('context_fold', { action: 'replace', changes: [{ start_id: 'f000001', end_id: last, text: 'Export fixed: export.yml now points at db-replica-9:6432.' }] });
  await dsh.step();
  const after = dsh.shown();
  assert.equal(after.filter((line) => line.startsWith('[fold]')).length, 1);
  assert.match(after.find((line) => line.startsWith('[fold]')), /f000002[\s\S]*Export fixed/);
  assert.match(after[after.length - 1], /Next, the billing report/);
  assert.match(await dsh.run('context_fold', { action: 'recover', id: 'f000002' }), /Why does the nightly export fail\?[\s\S]*Fixed: export\.yml/);

  // What was said is in the transcript once.
  const transcripts = readdirSync(join(store, 'memory', 'alice', 'transcripts'));
  assert.equal(transcripts.length, 1);
  const said = readFileSync(join(store, 'memory', 'alice', 'transcripts', transcripts[0]), 'utf8');
  assert.equal(said.match(/Why does the nightly export fail/g).length, 1);
  assert.doesNotMatch(said, /memst_fold|memory_index|system-reminder/);
  assert.match((await dsh.commands.get('memory').handler({ rawInput: 'context', agent: { session: dsh.session } })).text, /1 folded/);
});

test('a large tool output is put aside; a reminder enters when the window fills; memory files are kept out of reach', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const dsh = fakeDsh(store, { offloadTokens: 500, window: 100_000 });
  const post = dsh.handlers.get('tools/post-execute');
  const agent = { session: dsh.session };
  const rows = Array.from({ length: 800 }, (_, n) => `row ${n + 1}: ${n === 399 ? 'passport XK-4471' : 'nothing'}`).join('\n');
  const accept = async () => ({ kind: 'accept' });
  assert.deepEqual(await post({ name: 'bash', agent }, { content: [{ type: 'text', text: 'short' }] }, accept), { kind: 'accept' });
  assert.deepEqual(await post({ name: 'memory_read', agent }, { content: [{ type: 'text', text: rows }] }, accept), { kind: 'accept' });
  const patched = await post({ name: 'bash', agent }, { content: [{ type: 'text', text: rows }] }, accept);
  assert.match(patched.content[0].text, /^row 1: nothing[\s\S]*put aside as t000001[\s\S]*row 800: nothing$/);
  assert.match(await dsh.run('context_fold', { action: 'recover', id: 't000001', offset: rows.indexOf('row 400'), budget: 50 }), /^row 400: passport XK-4471/);
  const offloadStats = await dsh.api(`/api/memst-dsh/session?sessionId=${dsh.session.id}`);
  assert.equal(offloadStats.body.archive.outputs.length, 1);
  assert.equal(offloadStats.body.archive.outputs[0].recovery_calls, 1);
  assert.ok(offloadStats.body.archive.outputs[0].net_tokens > 0);
  assert.match(await dsh.run('context_fold', { action: 'recover', id: 't000001', offset: rows.indexOf('row 400'), budget: 50 }), /already returned earlier/);
  await assert.rejects(dsh.run('context_fold', { action: 'recover', id: 't000001', offset: rows.length + 1 }), /beyond t000001's \d+ characters/);
  assert.match(await dsh.run('context_fold', { action: 'recover', id: 't000001', queries: ['no such line'] }), /No lines in t000001/);
  await dsh.run('memory_forget', { phrases: ['XK-4471'] });
  assert.doesNotMatch(await dsh.run('context_fold', { action: 'recover', id: 't000001' }), /XK-4471/);

  // Below half the window: nothing. Past it: once, at the start of a turn.
  assert.equal((await dsh.step([dsh.user('Start.')])).messages.filter((m) => m.source?.form === 'notice').length, 0);
  dsh.assistant('Started.', [], { inputTokens: 1_000, cacheReadTokens: 59_000 });
  assert.equal((await dsh.step()).messages.length, 0);
  const reminded = await dsh.step([dsh.user('Go on.')]);
  assert.match(reminded.messages[1].content[0].text, /^<memst_context>The conversation is at 60K of 100K tokens/);
  assert.equal((await dsh.step()).messages.length, 0);
  // Nearly full: at every step, unless the last reminder is still the newest message.
  dsh.assistant('Going on.', [], { inputTokens: 85_000 });
  assert.match((await dsh.step()).messages[0].content[0].text, /urgent="true"/);
  assert.equal((await dsh.step()).messages.length, 0);

  const pre = dsh.handlers.get('tools/pre-execute');
  const allow = async () => ({ kind: 'allow' });
  assert.equal((await pre({ name: 'read', agent, arguments: { file_path: join(store, 'memory', 'alice', 'MEMORY.md') } }, allow)).kind, 'deny');
  assert.equal((await pre({ name: 'bash', agent, arguments: { command: `cat ${join(store, 'memory')}/alice/notes/*` } }, allow)).kind, 'deny');
  assert.equal((await pre({ name: 'read', agent, arguments: { file_path: 'README.md' } }, allow)).kind, 'allow');
  assert.ok(insideMemory(store, '/', join(store, 'memory')) && !insideMemory(store, '/', store));
});

test('settings come from the config entry, then the environment; folding is off for a reader or with no transcript', () => {
  const env = { MEMST_STORE: '/tmp/a', MEMST_OWNER: 'env owner', MEMST_FOLD_AT: '0.3' };
  const fromBoth = settingsFrom({ owner: 'cfg', window: 64000 }, env);
  assert.deepEqual([fromBoth.store, fromBoth.owner, fromBoth.foldAt, fromBoth.window, fromBoth.fold], ['/tmp/a', 'cfg', 0.3, 64000, true]);
  assert.equal(settingsFrom({}, env).owner, 'env-owner');
  assert.equal(settingsFrom({ readOnly: true }, {}).fold, false);
  assert.equal(settingsFrom({}, { MEMST_RECORD: '0' }).fold, false);
  assert.equal(settingsFrom({ fold: false }, {}).fold, false);
  assert.deepEqual(hostMessages([{ id: 'a', role: 'system', content: [] }, { id: 'b', role: 'user', content: [{ type: 'text', text: 'x' }], source: { kind: KIND, form: 'fold', fold: 'f000001' } }]), [{ id: 'b', role: 'user', text: '', fold: 'f000001' }]);
});

test('the web API tunes one session, rejects stale writes, and restores its overrides', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const first = fakeDsh(store);
  await first.step([first.user('Tune this session.')]);
  const initial = await first.api(`/api/memst-dsh/session?sessionId=${first.session.id}`);
  assert.equal(initial.status, 200);
  assert.equal(initial.body.live, true);
  assert.equal(initial.body.settings.record, true);
  assert.equal(initial.body.settings.fold, true);
  assert.equal(initial.body.memory.owner, 'alice');

  const changed = await first.api('/api/memst-dsh/settings', 'POST', {
    sessionId: first.session.id,
    revision: initial.body.revision,
    overrides: { record: false, fold: false, foldAt: 0.4, offloadTokens: 0 },
  });
  assert.equal(changed.status, 200);
  assert.equal(changed.body.revision, 1);
  assert.deepEqual(changed.body.settings, { ...initial.body.settings, record: false, fold: false, foldAt: 0.4, offloadTokens: 0 });
  assert.equal(first.events.at(-1).type, 'memst/settings');
  await assert.rejects(first.run('context_fold', { action: 'find' }), /Folding is not available/);

  const stale = await first.api('/api/memst-dsh/settings', 'POST', { sessionId: first.session.id, revision: 0, overrides: {} });
  assert.equal(stale.status, 409);
  const restored = fakeDsh(store, {}, first);
  const again = await restored.api(`/api/memst-dsh/session?sessionId=${first.session.id}`);
  assert.equal(again.body.revision, 1);
  assert.deepEqual(again.body.settings, changed.body.settings);

  const detached = fakeDsh(store, {}, first);
  detached.detach();
  const stored = await detached.api(`/api/memst-dsh/session?sessionId=${first.session.id}`);
  assert.equal(stored.status, 200);
  assert.equal(stored.body.live, false);
  assert.equal(stored.body.health, 'stored');
  assert.equal(stored.body.readOnly, true);
  assert.equal(stored.body.sessionId, first.session.id);
  assert.equal(typeof stored.body.archive.messages, 'number');
  assert.equal(stored.body.revision, 0);
  const refused = await detached.api('/api/memst-dsh/settings', 'POST', { sessionId: first.session.id, revision: 0, overrides: {} });
  assert.equal(refused.status, 404);

  const other = fakeDsh(store);
  const untouched = await other.api(`/api/memst-dsh/session?sessionId=${other.session.id}`);
  assert.equal(untouched.body.settings.record, true);
  assert.equal(untouched.body.settings.fold, true);
});

test('a full recovery replaces the preview and removes its token cost', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const dsh = fakeDsh(store, { offloadTokens: 500 });
  const post = dsh.handlers.get('tools/post-execute');
  const agent = { session: dsh.session };
  const rows = Array.from({ length: 800 }, (_, n) => `row ${n + 1}: value ${n * 7}`).join('\n');
  dsh.assistant('', [{ id: 'c1', name: 'bash', arguments: '{}' }]);
  dsh.result('c1', rows);
  const patched = await post({ name: 'bash', agent }, { content: [{ type: 'text', text: rows }] }, async () => ({ kind: 'accept' }));
  dsh.events.at(-1).data.message.content = patched.content;
  const text = await dsh.run('context_fold', { action: 'recover', id: 't000001', budget: 50_000 });
  assert.match(text, /the preview was removed because the whole output/);
  const shown = dsh.shown();
  assert.ok(shown.some((line) => line.includes('output t000001 was fully recovered')));
  assert.ok(!shown.some((line) => line.includes('put aside as t000001')));

  const stats = await dsh.api(`/api/memst-dsh/session?sessionId=${dsh.session.id}`);
  const output = stats.body.archive.outputs[0];
  assert.equal(output.preview_tokens, 0);
  assert.equal(output.preview_recovered, true);
  assert.equal(output.net_tokens, 0);
  assert.deepEqual(covered([[0, 10], [10, 20]], 20), true);
  assert.deepEqual(covered([[0, 10], [11, 20]], 20), false);
});

test('the cost policy reminds once a turn when the finished work has cost more than folding it would; recover by words', async () => {
  const store = mkdtempSync(join(tmpdir(), 'memst-dsh-'));
  const dsh = fakeDsh(store, { foldPolicy: 'cost', foldRates: [10, 1, 50], window: 200_000 });
  const notices = (decision) => decision.messages.filter((m) => m.source?.form === 'notice');
  await dsh.step([dsh.user('Survey it.')]);
  // About 7,500 tokens of finished work, one line of which matters later.
  dsh.assistant(`${'filler line\n'.repeat(2500)}the door code is 4417\n`, [], { inputTokens: 9_000 });
  // The work pays about 6,900 a request; a fold costs about 44,000: seven requests. A message that enters a
  // step is archived at the next one, so at the first step of a turn the work of the turn before is not yet
  // counted as finished, and the first of these turns pays nothing.
  let turns = 0;
  let reminded = [];
  while (!reminded.length && turns < 20) {
    reminded = notices(await dsh.step([dsh.user(`Next thing ${++turns}.`)]));
    dsh.assistant('Done.', [], { inputTokens: 9_000 });
  }
  assert.equal(turns, 8);
  assert.match(reminded[0].content[0].text, /^<memst_context>The finished work m\d+\.\.m\d+ \(about \d+K tokens\) has now cost more/);
  // Within the turn it is not said again.
  assert.equal(notices(await dsh.step()).length, 0);
  // A detail is read back by its words, not by reading everything.
  const where = (await dsh.run('context_fold', { action: 'find', queries: ['door code'] })).match(/^m\d+/)[0];
  const found = await dsh.run('context_fold', { action: 'recover', id: where, queries: ['door code'] });
  assert.match(found, /the door code is 4417/);
  assert.ok(found.length < 300, found);
});
