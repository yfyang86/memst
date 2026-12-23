// A `memst mcp serve` child process, and the conversation with it.
import { spawn } from 'node:child_process';
import { homedir, userInfo } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';

function number(value, fallback, low, high) {
  const parsed = Number(value);
  return value !== undefined && value !== '' && value !== null && Number.isFinite(parsed) && parsed >= low && parsed <= high ? parsed : fallback;
}

/** The plugin's settings: its config entry first, then the environment, then defaults. */
export function settingsFrom(config = {}, env = process.env) {
  const plain = (name) => String(name).replace(/[^A-Za-z0-9_.-]/g, '-').replace(/^\.+/, '').slice(0, 64) || 'default';
  let user = 'default';
  try {
    user = userInfo().username;
  } catch {
    // no user database (some containers): keep the default
  }
  const pick = (key, name) => (config[key] !== undefined && config[key] !== null ? config[key] : env[name]);
  const flag = (key, name, fallback) => {
    const value = pick(key, name);
    if (value === undefined || value === '') return fallback;
    return !(value === false || value === '0' || value === 'false');
  };
  const store = String(pick('store', 'MEMST_STORE') || join(homedir(), '.memst')).replace(/^~(?=$|\/)/, homedir());
  const readOnly = flag('readOnly', 'MEMST_READ_ONLY', false);
  const record = flag('record', 'MEMST_RECORD', true);
  return {
    bin: String(pick('bin', 'MEMST_BIN') || 'memst'),
    store: resolve(store),
    owner: plain(pick('owner', 'MEMST_OWNER') || user),
    readOnly,
    screening: String(pick('screening', 'MEMST_SCREENING') || 'quarantine'),
    embedder: String(pick('embedder', 'MEMST_EMBEDDER') || 'none'),
    record,
    // Archiving writes, and is a record of what was said.
    fold: flag('fold', 'MEMST_FOLD', true) && !readOnly && record,
    offloadTokens: number(pick('offloadTokens', 'MEMST_OFFLOAD_TOKENS'), 2500, 0, 1_000_000),
    foldAt: number(pick('foldAt', 'MEMST_FOLD_AT'), 0.5, 0.01, 1),
    foldUrgentAt: number(pick('foldUrgentAt', 'MEMST_FOLD_URGENT_AT'), 0.8, 0.01, 1),
    // When to remind: 'share' of the window, 'cost' (carrying the finished work has cost more than folding it would), 'never'.
    foldPolicy: ['cost', 'never'].includes(String(pick('foldPolicy', 'MEMST_FOLD_POLICY'))) ? String(pick('foldPolicy', 'MEMST_FOLD_POLICY')) : 'share',
    // For 'cost': the prices of input, cached input and output, as three numbers or "a,b,c".
    foldRates: rates(pick('foldRates', 'MEMST_FOLD_RATES')),
    foldCaution: number(pick('foldCaution', 'MEMST_FOLD_CAUTION'), 1, 0.1, 100),
    // The window to measure against, when it is not the model's own (0: the model's).
    window: number(pick('window', 'MEMST_WINDOW'), 0, 0, 100_000_000),
  };
}

function rates(value) {
  const parts = (Array.isArray(value) ? value : String(value ?? '').split(',')).map(Number);
  return parts.length === 3 && parts.every((n) => Number.isFinite(n) && n >= 0) && parts[1] > 0 && parts[0] >= parts[1] ? parts : undefined;
}

export class MemstClient {
  constructor(settings, clientName = 'dsh') {
    this.settings = settings;
    this.clientName = clientName;
    this.nextId = 1;
    this.waiting = new Map();
    this.child = undefined;
    this.ready = undefined;
    /** Set when the program could not be started; every later call fails with it. */
    this.unavailable = undefined;
  }

  start() {
    if (this.ready) return this.ready;
    const s = this.settings;
    const args = ['--store', s.store, 'mcp', '--owner', s.owner, '--embedder', s.embedder, 'serve', '--screening', s.screening];
    if (s.readOnly) args.push('--read-only');
    const child = spawn(s.bin, args, { stdio: ['pipe', 'pipe', 'pipe'] });
    this.child = child;
    this.hold(false); // an idle memst does not keep the host from exiting
    let stderr = '';
    child.stderr.on('data', (chunk) => (stderr = (stderr + chunk).slice(-2000)));
    const fail = (reason) => {
      this.child = undefined;
      this.ready = undefined;
      for (const pending of this.waiting.values()) pending.reject(new Error(reason));
      this.waiting.clear();
    };
    child.on('error', (error) => {
      this.unavailable =
        error.code === 'ENOENT' ? `MemSt is not installed: could not run "${s.bin}". Install memst or set MEMST_BIN.` : `MemSt could not be started: ${error.message}`;
      fail(this.unavailable);
    });
    child.on('exit', (code) => {
      const detail = stderr.split('\n').filter((line) => line && !line.startsWith('memst: serving')).pop();
      fail(`memst stopped${code === null ? '' : ` with status ${code}`}${detail ? `: ${detail}` : ''}`);
    });
    createInterface({ input: child.stdout }).on('line', (line) => {
      let message;
      try {
        message = JSON.parse(line);
      } catch {
        return; // not a protocol line
      }
      const pending = this.waiting.get(message.id);
      if (!pending) return;
      this.waiting.delete(message.id);
      if (message.error) pending.reject(new Error(message.error.message ?? 'memst refused the request'));
      else pending.resolve(message.result);
    });
    this.ready = this.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: this.clientName, version: '1' } }).then(() => undefined);
    return this.ready;
  }

  /**
   * Whether the child process keeps the host's event loop alive. It does
   * while a request is waiting for its answer, so that the last thing a
   * session archives is not cut off, and not otherwise: a host that has
   * finished its task exits, and memst ends when its input closes.
   */
  hold(on) {
    const child = this.child;
    if (!child) return;
    for (const handle of [child, child.stdin, child.stdout, child.stderr]) {
      try {
        if (on) handle?.ref?.();
        else handle?.unref?.();
      } catch {
        // a closed stream
      }
    }
  }

  request(method, params, timeoutMs = 30_000) {
    return new Promise((resolveRequest, reject) => {
      if (this.unavailable) return reject(new Error(this.unavailable));
      if (!this.child) return reject(new Error('memst is not running'));
      const id = this.nextId++;
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        if (!this.waiting.size) this.hold(false);
        reject(new Error(`memst did not answer within ${timeoutMs / 1000} seconds`));
      }, timeoutMs);
      const settled = () => {
        clearTimeout(timer);
        if (!this.waiting.size) this.hold(false);
      };
      this.waiting.set(id, {
        resolve: (value) => (settled(), resolveRequest(value)),
        reject: (error) => (settled(), reject(error)),
      });
      this.hold(true);
      this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
    });
  }

  /** Call one of the server's tools. Returns `{ text, isError }`. */
  async call(tool, args = {}) {
    if (this.unavailable) throw new Error(this.unavailable);
    await this.start();
    const result = await this.request('tools/call', { name: tool, arguments: args });
    const text = (result?.content ?? []).map((part) => part.text ?? '').join('\n');
    return { text, isError: result?.isError === true };
  }

  close() {
    const child = this.child;
    this.child = undefined;
    this.ready = undefined;
    child?.stdin.end();
  }
}
