const BOOLEAN_FIELDS = new Set(['record', 'fold']);
const POLICIES = new Set(['share', 'cost', 'never']);

export function normalizeOverrides(input, defaults) {
  if (input === undefined || input === null) return {};
  if (typeof input !== 'object' || Array.isArray(input)) throw Object.assign(new Error('settings must be an object'), { statusCode: 400 });
  const out = {};
  for (const [key, value] of Object.entries(input)) {
    if (BOOLEAN_FIELDS.has(key)) {
      if (typeof value !== 'boolean') throw Object.assign(new Error(`${key} must be true or false`), { statusCode: 400 });
      out[key] = value;
    } else if (key === 'foldPolicy') {
      if (!POLICIES.has(value)) throw Object.assign(new Error('foldPolicy must be share, cost or never'), { statusCode: 400 });
      out[key] = value;
    } else if (key === 'foldAt' || key === 'foldUrgentAt') {
      if (typeof value !== 'number' || !Number.isFinite(value) || value < 0.01 || value > 1) throw Object.assign(new Error(`${key} must be between 0.01 and 1`), { statusCode: 400 });
      out[key] = value;
    } else if (key === 'offloadTokens') {
      if (!Number.isSafeInteger(value) || value < 0 || value > 1_000_000) throw Object.assign(new Error('offloadTokens must be an integer between 0 and 1000000'), { statusCode: 400 });
      out[key] = value;
    } else if (key === 'window') {
      if (!Number.isSafeInteger(value) || value < 0 || value > 100_000_000) throw Object.assign(new Error('window must be an integer between 0 and 100000000'), { statusCode: 400 });
      out[key] = value;
    } else {
      throw Object.assign(new Error(`unknown setting: ${key}`), { statusCode: 400 });
    }
  }
  const effective = { ...defaults, ...out };
  if (effective.foldAt > effective.foldUrgentAt) throw Object.assign(new Error('foldAt must not exceed foldUrgentAt'), { statusCode: 400 });
  return out;
}

export function parseMemoryStatus(text) {
  const values = new Map(String(text).split('\n').map((line) => {
    const at = line.indexOf(':');
    return at < 0 ? [line, ''] : [line.slice(0, at), line.slice(at + 1).trim()];
  }));
  const integer = (key) => Number(values.get(key) ?? 0) || 0;
  return {
    owner: values.get('owner') ?? '',
    access: values.get('access') ?? '',
    notes: integer('notes'),
    review: integer("waiting for the user's review"),
    transcripts: integer('sessions with a transcript'),
    revisions: integer('revisions'),
  };
}

function writeJson(res, status, body) {
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
    'referrer-policy': 'no-referrer',
  });
  res.end(JSON.stringify(body));
}

function allowed(req, write) {
  const address = req.socket?.remoteAddress;
  if (!['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(address)) return false;
  const site = req.headers?.['sec-fetch-site'];
  if (site && !['same-origin', 'same-site', 'none'].includes(site)) return false;
  if (write && req.headers?.['x-memst-dsh'] !== '1') return false;
  return true;
}

async function body(req) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    const buffer = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    size += buffer.length;
    if (size > 16_384) throw Object.assign(new Error('request body is too large'), { statusCode: 413 });
    chunks.push(buffer);
  }
  try {
    const value = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('object expected');
    return value;
  } catch {
    throw Object.assign(new Error('a JSON object is required'), { statusCode: 400 });
  }
}

function sessionId(value) {
  const id = String(value ?? '');
  if (!id || id.length > 256) throw Object.assign(new Error('sessionId is required'), { statusCode: 400 });
  return id;
}

export function makeSessionRoutes(deps) {
  const handle = (method, write, action) => async (req, res) => {
    if (!allowed(req, write)) {
      writeJson(res, 403, { error: 'forbidden' });
      return;
    }
    if (req.method !== method) {
      writeJson(res, 405, { error: 'method not allowed' });
      return;
    }
    try {
      const input = write ? await body(req) : Object.fromEntries(new URL(req.url ?? '/', 'http://localhost').searchParams);
      writeJson(res, 200, await action(input));
    } catch (error) {
      writeJson(res, Number(error.statusCode) || 500, { error: error.message });
    }
  };
  return [
    { kind: 'exact', path: '/api/memst-dsh/session', handler: handle('GET', false, (input) => deps.snapshot(sessionId(input.sessionId))) },
    { kind: 'exact', path: '/api/memst-dsh/settings', handler: handle('POST', true, (input) => deps.update(sessionId(input.sessionId), input.revision, input.overrides)) },
    { kind: 'exact', path: '/api/memst-dsh/sync', handler: handle('POST', true, (input) => deps.sync(sessionId(input.sessionId))) },
    { kind: 'exact', path: '/api/memst-dsh/fleet', handler: handle('GET', false, (input) => deps.fleet(sessionId(input.sessionId))) },
  ];
}

export function registerSessionRoutes(ctx, deps) {
  const attach = () => {
    const disposers = makeSessionRoutes(deps).map((route) => ctx.webServer.register(route));
    return () => {
      for (const dispose of disposers.splice(0)) dispose?.();
    };
  };
  if (typeof ctx.effect === 'function') return ctx.effect(attach, 'memst: web routes');
  return attach();
}
