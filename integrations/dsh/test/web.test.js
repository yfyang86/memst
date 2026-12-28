import assert from 'node:assert/strict';
import { Readable } from 'node:stream';
import { test } from 'node:test';
import { makeSessionRoutes, normalizeOverrides, parseMemoryStatus } from '../web.js';

const defaults = { foldAt: 0.5, foldUrgentAt: 0.8 };

test('session overrides accept known fields and reject invalid values', () => {
  assert.deepEqual(normalizeOverrides({ record: false, foldPolicy: 'cost', foldAt: 0.4, offloadTokens: 0, window: 64000 }, defaults), {
    record: false,
    foldPolicy: 'cost',
    foldAt: 0.4,
    offloadTokens: 0,
    window: 64000,
  });
  assert.throws(() => normalizeOverrides({ owner: 'other' }, defaults), /unknown setting/);
  assert.throws(() => normalizeOverrides({ foldAt: 0.9 }, defaults), /must not exceed/);
  assert.throws(() => normalizeOverrides({ offloadTokens: 1.5 }, defaults), /integer/);
  assert.throws(() => normalizeOverrides({ foldPolicy: 'always' }, defaults), /share, cost or never/);
});

test('memory status becomes a typed snapshot', () => {
  assert.deepEqual(parseMemoryStatus('owner: alice\naccess: read and write\nnotes: 12\nwaiting for the user\'s review: 2\nsessions with a transcript: 4\nrevisions: 8'), {
    owner: 'alice', access: 'read and write', notes: 12, review: 2, transcripts: 4, revisions: 8,
  });
});

test('web routes fence writes and preserve API error statuses', async () => {
  const routes = makeSessionRoutes({
    snapshot: async (id) => ({ sessionId: id }),
    update: async () => { throw Object.assign(new Error('stale'), { statusCode: 409 }); },
    sync: async (id) => ({ sessionId: id, synced: true }),
  });
  const settings = routes.find((route) => route.path === '/api/memst-dsh/settings');
  const invoke = async (route, { method = 'GET', input, address = '127.0.0.1', marker = true } = {}) => {
    const req = Readable.from(input === undefined ? [] : [JSON.stringify(input)]);
    req.method = method;
    req.url = '/';
    req.socket = { remoteAddress: address };
    req.headers = { 'sec-fetch-site': 'same-origin', ...(marker ? { 'x-memst-dsh': '1' } : {}) };
    const response = {};
    await route.handler(req, {
      writeHead(status) { response.status = status; },
      end(text) { response.body = JSON.parse(text); },
    });
    return response;
  };
  assert.deepEqual(await invoke(settings, { method: 'POST', input: { sessionId: 's1', revision: 0, overrides: {} } }), { status: 409, body: { error: 'stale' } });
  assert.equal((await invoke(settings, { method: 'POST', input: {}, marker: false })).status, 403);
  assert.equal((await invoke(settings, { method: 'POST', input: {}, address: '192.0.2.1' })).status, 403);
  assert.equal((await invoke(routes[0], { method: 'GET' })).status, 400);
});
