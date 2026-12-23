// The plugin, driven by a stand-in for dsh, against the real memst program.
//
//   MEMST_BIN=target/debug/memst node --test integrations/dsh/test/*.test.js

import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createPlugin, hostMessages, insideMemory, KIND, settingsFrom } from '../index.js';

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

function fakeDsh(store, more = {}) {
  const handlers = new Map();
  const tools = new Map();
  const commands = new Map();
  const sections = [];
  const ctx = {
    on: (event, handler) => handlers.set(event, handler),
    tools: { register: (definition) => tools.set(definition.name, definition) },
    systemPrompt: { section: (section) => sections.push(section) },
    inject: (_services, callback) => callback({ commands: { register: (command) => commands.set(command.name, command) } }),
  };
  const settings = { ...settingsFrom({}, { MEMST_BIN: BIN, MEMST_STORE: store, MEMST_OWNER: 'alice' }), ...more };
  createPlugin(settings)(ctx);
  const { session, events, listeners } = fakeSession('session-' + Math.random().toString(36).slice(2, 10));
  listeners.push((s, event) => handlers.get('session/event')?.(s, event));
  const agent = { session };
  let n = 0;
  const id = () => `msg-${++n}`;
  const host = {
    session,
    events,
    tools,
    commands,
    sections,
    handlers,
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
