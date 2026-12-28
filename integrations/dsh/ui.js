window.__ModuleLoader__.load({
  id: 'memst-dsh',
  factory: (require) => {
    const React = require('react');
    const h = React.createElement;
    const API = {
      session: 'api/memst-dsh/session',
      settings: 'api/memst-dsh/settings',
      sync: 'api/memst-dsh/sync',
      fleet: 'api/memst-dsh/fleet',
    };
    const FIELDS = ['record', 'fold', 'foldPolicy', 'foldAt', 'foldUrgentAt', 'offloadTokens', 'window'];

    async function request(path, options = {}) {
      const controller = new AbortController();
      let timer;
      if (options.signal) options.signal.addEventListener('abort', () => controller.abort(), { once: true });
      try {
        const response = await Promise.race([
          fetch(path, {
            method: options.method ?? 'GET',
            cache: 'no-store',
            headers: options.body ? { 'content-type': 'application/json', 'x-memst-dsh': '1' } : undefined,
            body: options.body ? JSON.stringify(options.body) : undefined,
            signal: controller.signal,
          }),
          new Promise((_, reject) => {
            timer = window.setTimeout(() => {
              controller.abort();
              reject(new Error('Memory request timed out. Check DSH and MemSt, then retry.'));
            }, 15_000);
          }),
        ]);
        const value = await response.json();
        if (!response.ok) throw new Error(value.error ?? `request failed: ${response.status}`);
        return value;
      } catch (error) {
        if (error?.name === 'AbortError') throw new Error('Memory request timed out. Check DSH and MemSt, then retry.');
        throw error;
      } finally {
        window.clearTimeout(timer);
      }
    }

    function tokens(value) {
      const number = Number(value) || 0;
      if (number >= 1_000_000) return `${(number / 1_000_000).toFixed(1)}M`;
      if (number >= 1000) return `${(number / 1000).toFixed(1)}K`;
      return String(number);
    }

    function signedTokens(value) {
      const number = Number(value) || 0;
      return number > 0 ? `+${tokens(number)}` : number < 0 ? `-${tokens(-number)}` : '0';
    }

    function AgentCard({ agent, selected, onSelect }) {
      const share = agent.contextWindow > 0 ? Math.round((agent.peakTokens / agent.contextWindow) * 100) : 0;
      return h('button', { className: 'memst-agent-card', 'data-selected': selected || undefined, 'data-net': agent.netTokens < 0 ? 'negative' : 'positive', onClick: () => onSelect(agent.id) },
        h('span', { className: 'memst-agent-name' }, agent.label),
        h('span', { className: 'memst-agent-meta' }, `${tokens(agent.modelTokens)} · ${agent.modelCalls} calls`),
        h('span', { className: 'memst-agent-stats' },
          h('span', null, `${agent.offloaded} offloaded`),
          h('strong', { 'data-net': agent.netTokens < 0 ? 'negative' : 'positive' }, signedTokens(agent.netTokens))),
        h('span', { className: 'memst-agent-foot' }, agent.traceError ? 'Trace error' : `${share}% peak${agent.live ? ' · live' : ''}`));
    }

    function AgentFleet({ sessionId, onSession }) {
      const [data, setData] = React.useState(null);
      const [selected, setSelected] = React.useState(null);
      const [error, setError] = React.useState('');
      const [busy, setBusy] = React.useState(false);
      const load = React.useCallback(async () => {
        setBusy(true);
        try {
          const value = await request(`${API.fleet}?sessionId=${encodeURIComponent(sessionId)}`);
          setData(value);
          setSelected((current) => current ?? value.rootId);
          setError('');
        } catch (reason) {
          setError(reason.message);
        } finally {
          setBusy(false);
        }
      }, [sessionId]);
      React.useEffect(() => {
        setData(null);
        setSelected(null);
        load();
      }, [load]);
      if (!data) {
        return h('section', { className: 'memst-view', 'data-dsh-plugin': 'memst-dsh' },
          h('div', { className: 'memst-empty' }, h('h1', null, 'Agent memory fleet'), h('p', null, error || 'Loading agent memory…'), error ? h('button', { className: 'memst-button', onClick: load }, 'Retry') : null));
      }
      const agents = data.agents ?? [];
      const totals = data.totals ?? {};
      const root = agents.find((agent) => agent.parent === undefined) ?? agents[0];
      const children = agents.filter((agent) => agent !== root);
      const current = agents.find((agent) => agent.id === selected) ?? root;
      const memory = data.memory ?? {};
      return h('section', { className: 'memst-view', 'data-dsh-plugin': 'memst-dsh' },
        h('div', { className: 'memst-container' },
          h('header', { className: 'memst-header' },
            h('div', null,
              h('h1', null, 'Agent memory fleet'),
              h('p', { className: 'memst-muted' }, 'Multi-agent context, memory sharing, and offload efficiency')),
            h('div', { className: 'memst-header-actions' },
              h('button', { className: 'memst-button', onClick: onSession }, 'Session'),
              h('button', { className: 'memst-button', disabled: busy, onClick: load }, 'Refresh'))),
          error ? h('div', { className: 'memst-notice', 'data-kind': 'error', role: 'alert' }, error) : null,
          h('div', { className: 'memst-fleet-summary' },
            h('article', { className: 'memst-card' }, h('span', null, 'Agents'), h('strong', null, String(totals.agents ?? 0)), h('small', null, `${totals.live ?? 0} live`)),
            h('article', { className: 'memst-card' }, h('span', null, 'Model volume'), h('strong', null, tokens(totals.modelTokens)), h('small', null, `${totals.modelCalls ?? 0} calls`)),
            h('article', { className: 'memst-card' }, h('span', null, 'Offloaded'), h('strong', null, String(totals.offloaded ?? 0)), h('small', null, `${totals.recoveryCalls ?? 0} recoveries`)),
            h('article', { className: 'memst-card' }, h('span', null, 'Net saved'), h('strong', { 'data-net': totals.netTokens < 0 ? 'negative' : 'positive' }, signedTokens(totals.netTokens)), h('small', null, `${totals.previewsCollapsed ?? 0} previews collapsed`)),
            h('article', { className: 'memst-card' }, h('span', null, 'Negative outputs'), h('strong', { 'data-net': totals.negativeOutputs ? 'negative' : 'positive' }, String(totals.negativeOutputs ?? 0)), h('small', null, `${totals.traceErrors ?? 0} trace errors`))),
          h('div', { className: 'memst-fleet-layout' },
            h('article', { className: 'memst-card memst-fleet-network' },
              h('div', { className: 'memst-card-heading' },
                h('div', null, h('h2', null, 'Agent network'), h('p', { className: 'memst-muted' }, 'Select an agent to inspect its memory and compression performance.'))),
              root ? h('div', { className: 'memst-root-agent' }, h(AgentCard, { agent: root, selected: current?.id === root.id, onSelect: setSelected })) : null,
              h('div', { className: 'memst-agent-grid' }, children.map((agent) => h(AgentCard, { key: agent.id, agent, selected: current?.id === agent.id, onSelect: setSelected })))),
            h('aside', { className: 'memst-fleet-details' },
              current ? h('article', { className: 'memst-card' },
                h('div', { className: 'memst-card-heading' },
                  h('div', null, h('h2', null, current.label), h('p', { className: 'memst-muted' }, current.live ? 'Live session' : 'Stored session')),
                  h('span', { className: 'memst-status', 'data-health': current.traceError ? 'degraded' : 'ready' }, current.traceError ? 'Trace error' : 'Connected')),
                current.traceError ? h('p', { className: 'memst-notice', 'data-kind': 'error' }, current.traceError) : null,
                h('dl', { className: 'memst-facts' },
                  h('div', null, h('dt', null, 'Model volume'), h('dd', null, tokens(current.modelTokens))),
                  h('div', null, h('dt', null, 'Peak request'), h('dd', null, tokens(current.peakTokens))),
                  h('div', null, h('dt', null, 'Archive messages'), h('dd', null, String(current.archiveMessages))),
                  h('div', null, h('dt', null, 'Archive tokens'), h('dd', null, tokens(current.archiveTokens))),
                  h('div', null, h('dt', null, 'Original / preview'), h('dd', null, `${tokens(current.originalTokens)} / ${tokens(current.previewTokens)}`)),
                  h('div', null, h('dt', null, 'Recovered'), h('dd', null, tokens(current.recoveredTokens))),
                  h('div', null, h('dt', null, 'Net saved'), h('dd', { 'data-net': current.netTokens < 0 ? 'negative' : 'positive' }, signedTokens(current.netTokens))),
                  h('div', null, h('dt', null, 'Negative outputs'), h('dd', null, String(current.negativeOutputs))),
                  h('div', null, h('dt', null, 'Memory reads'), h('dd', null, String(current.memoryReads))),
                  h('div', null, h('dt', null, 'Memory writes'), h('dd', null, String(current.memoryWrites))),
                  h('div', null, h('dt', null, 'Folds'), h('dd', null, String(current.folds))),
                  h('div', null, h('dt', null, 'Previews collapsed'), h('dd', null, String(current.previewsCollapsed))))) : null,
              h('article', { className: 'memst-card' },
                h('div', { className: 'memst-card-heading' }, h('h2', null, 'Shared long-term memory')),
                h('p', { className: 'memst-muted' }, `${memory.owner ?? ''} · ${memory.notes ?? 0} notes · ${memory.review ?? 0} to review`),
                h('div', { className: 'memst-shared-row' }, h('span', null, 'Cross-agent reads'), h('strong', null, String(totals.memoryReads ?? 0))),
                h('div', { className: 'memst-shared-row' }, h('span', null, 'Cross-agent writes'), h('strong', null, String(totals.memoryWrites ?? 0))),
                h('div', { className: 'memst-shared-row' }, h('span', null, 'Memory tool errors'), h('strong', { 'data-net': totals.memoryErrors ? 'negative' : 'positive' }, String(totals.memoryErrors ?? 0))),
                h('div', { className: 'memst-shared-row' }, h('span', null, 'Transcript sessions'), h('strong', null, String(memory.transcripts ?? 0))),
                h('div', { className: 'memst-shared-row' }, h('span', null, 'Memory revisions'), h('strong', null, String(memory.revisions ?? 0))))))));
    }

    function MemoryView({ sessionId }) {
      const [surface, setSurface] = React.useState('session');
      const [snapshot, setSnapshot] = React.useState(null);
      const [draft, setDraft] = React.useState(null);
      const [error, setError] = React.useState('');
      const [notice, setNotice] = React.useState('');
      const [busy, setBusy] = React.useState(false);
      const generation = React.useRef(0);
      const inFlight = React.useRef(false);

      const load = React.useCallback(async (quiet = false) => {
        if (inFlight.current) return;
        inFlight.current = true;
        const current = ++generation.current;
        if (!quiet) setError('');
        try {
          const value = await request(`${API.session}?sessionId=${encodeURIComponent(sessionId)}`);
          if (generation.current !== current) return;
          setSnapshot(value);
          setDraft(value.settings);
          setError('');
        } catch (reason) {
          if (generation.current === current) setError(reason.message);
        } finally {
          if (generation.current === current) inFlight.current = false;
        }
      }, [sessionId]);

      React.useEffect(() => {
        setSnapshot(null);
        setDraft(null);
        setNotice('');
        load();
        const timer = window.setInterval(() => load(true), 5000);
        return () => {
          generation.current += 1;
          inFlight.current = false;
          window.clearInterval(timer);
        };
      }, [load]);

      if (surface === 'fleet') return h(AgentFleet, { sessionId, onSession: () => setSurface('session') });

      const save = async (value) => {
        if (!snapshot || !value) return;
        setBusy(true);
        setNotice('');
        try {
          const overrides = {};
          for (const key of FIELDS) {
            if (value[key] !== snapshot.defaults[key]) overrides[key] = value[key];
          }
          const next = await request(API.settings, {
            method: 'POST',
            body: { sessionId, revision: snapshot.revision, overrides },
          });
          setSnapshot(next);
          setDraft(next.settings);
          setNotice('Saved. Changes apply from the next agent step.');
          setError('');
        } catch (reason) {
          setError(reason.message);
        } finally {
          setBusy(false);
        }
      };

      const sync = async () => {
        setBusy(true);
        setNotice('');
        try {
          const next = await request(API.sync, { method: 'POST', body: { sessionId } });
          setSnapshot(next);
          setDraft(next.settings);
          setNotice('Archive synchronized.');
          setError('');
        } catch (reason) {
          setError(reason.message);
        } finally {
          setBusy(false);
        }
      };

      if (!snapshot || !draft) {
        return h('section', { className: 'memst-view', 'data-dsh-plugin': 'memst-dsh' },
          h('div', { className: 'memst-empty' },
            h('h1', null, 'Memory'),
            h('p', null, error || 'Loading session memory…'),
            error ? h('button', { className: 'memst-button', onClick: () => load() }, 'Retry') : null));
      }

      const archive = snapshot.archive ?? {};
      const outputs = Array.isArray(archive.outputs) ? archive.outputs : [];
      const memory = snapshot.memory ?? {};
      const share = snapshot.window > 0 ? Math.min(100, Math.max(0, (snapshot.tokens / snapshot.window) * 100)) : 0;
      const update = (key, value) => setDraft((current) => {
        const next = { ...current, [key]: value };
        if (key === 'record' && !value) next.fold = false;
        return next;
      });
      const number = (key, value) => update(key, value === '' ? 0 : Number(value));
      const status = snapshot.health === 'ready' ? 'Connected' : snapshot.health === 'degraded' ? 'Folding stopped' : snapshot.health === 'stored' ? 'Stored session' : 'Unavailable';

      return h('section', { className: 'memst-view', 'data-dsh-plugin': 'memst-dsh' },
        h('div', { className: 'memst-container' },
          h('header', { className: 'memst-header' },
            h('div', null,
              h('h1', null, 'Memory'),
              h('p', { className: 'memst-muted' }, `${snapshot.owner} · ${snapshot.readOnly ? 'Read-only' : 'Read and write'}`)),
            h('div', { className: 'memst-header-actions' },
              h('button', { className: 'memst-button', onClick: () => setSurface('fleet') }, 'Agent fleet'),
              h('span', { className: 'memst-status', 'data-health': snapshot.health }, status),
              h('button', { className: 'memst-button', disabled: busy, onClick: () => load() }, 'Refresh'))),
          error ? h('div', { className: 'memst-notice', 'data-kind': 'error', role: 'alert' }, error) : null,
          notice ? h('div', { className: 'memst-notice', role: 'status' }, notice) : null,
          snapshot.live === false ? h('div', { className: 'memst-notice', role: 'status' }, 'This session is not live. Archive data and profile defaults are read-only; resume the session to sync or change settings.') : null,
          h('div', { className: 'memst-grid' },
            h('article', { className: 'memst-card' },
              h('div', { className: 'memst-card-heading' },
                h('h2', null, 'Session context'),
                h('span', { className: 'memst-muted' }, snapshot.folding ? 'Folding active' : 'Folding inactive')),
              snapshot.window > 0
                ? h(React.Fragment, null,
                    h('div', { className: 'memst-meter-label' },
                      h('span', null, 'Last model request'),
                      h('strong', null, `${tokens(snapshot.tokens)} / ${tokens(snapshot.window)} · ${Math.round(share)}%`)),
                    h('div', { className: 'memst-meter', role: 'meter', 'aria-valuenow': Math.round(share), 'aria-valuemin': 0, 'aria-valuemax': 100 },
                      h('div', { className: 'memst-meter-fill', style: { width: `${share}%` } })))
                : h('p', { className: 'memst-muted' }, 'The context window will appear after the first model request.'),
              h('dl', { className: 'memst-facts' },
                h('div', null, h('dt', null, 'Shown in archive'), h('dd', null, tokens(archive.shown_tokens))),
                h('div', null, h('dt', null, 'Archived total'), h('dd', null, tokens(archive.archived_tokens))),
                h('div', null, h('dt', null, 'Messages'), h('dd', null, String(archive.messages ?? 0))),
                h('div', null, h('dt', null, 'Folds'), h('dd', null, String(archive.folds ?? 0))),
                h('div', null, h('dt', null, 'Outputs put aside'), h('dd', null, String(archive.offloaded ?? 0)))),
              h('button', { className: 'memst-button', disabled: busy || snapshot.live === false, onClick: sync }, 'Sync archive now')),
            h('article', { className: 'memst-card' },
              h('div', { className: 'memst-card-heading' },
                h('h2', null, 'Long-term memory'),
                memory.review ? h('span', { className: 'memst-review' }, `${memory.review} to review`) : null),
              h('p', { className: 'memst-muted' }, 'Shared by this owner across sessions.'),
              h('dl', { className: 'memst-facts' },
                h('div', null, h('dt', null, 'Notes'), h('dd', null, String(memory.notes ?? 0))),
                h('div', null, h('dt', null, 'Waiting for review'), h('dd', null, String(memory.review ?? 0))),
                h('div', null, h('dt', null, 'Sessions with transcripts'), h('dd', null, String(memory.transcripts ?? 0))),
                h('div', null, h('dt', null, 'Memory revisions'), h('dd', null, String(memory.revisions ?? 0)))),
              h('p', { className: 'memst-hint' }, 'Use /memory notes, review, approve, pin or history for note management.'))),
          outputs.length ? h('article', { className: 'memst-card memst-outputs' },
            h('div', { className: 'memst-card-heading' },
              h('div', null,
                h('h2', null, 'Offload efficiency'),
                h('p', { className: 'memst-muted' }, 'Net = original - preview - recovered. Negative values mean recovery cost more context than it saved. A dash means the history predates tracking.'))),
            h('div', { className: 'memst-table-wrap' },
              h('table', { className: 'memst-table' },
                h('thead', null, h('tr', null,
                  h('th', null, 'Output'),
                  h('th', null, 'Original'),
                  h('th', null, 'Preview'),
                  h('th', null, 'Recovered'),
                  h('th', null, 'Calls'),
                  h('th', null, 'Net'))),
                h('tbody', null, outputs.map((output) => h('tr', { key: output.id },
                  h('td', null, output.id),
                  h('td', null, tokens(output.original_tokens)),
                  h('td', null, tokens(output.preview_tokens)),
                  h('td', null, output.recovery_tracked ? tokens(output.recovered_tokens) : '—'),
                  h('td', null, output.recovery_tracked ? String(output.recovery_calls ?? 0) : '—'),
                  h('td', output.recovery_tracked ? { 'data-net': output.net_tokens < 0 ? 'negative' : 'positive' } : { title: 'Recovery history predates tracking' }, output.recovery_tracked ? signedTokens(output.net_tokens) : '—'))))))) : null,
          h('article', { className: 'memst-card memst-settings' },
            h('div', { className: 'memst-card-heading' },
              h('div', null,
                h('h2', null, 'Session controls'),
                h('p', { className: 'memst-muted' }, 'Overrides for this session only. Changes apply from the next agent step.')),
              h('button', { className: 'memst-button', disabled: busy || snapshot.live === false, onClick: () => save(snapshot.defaults) }, 'Use profile defaults')),
            h('div', { className: 'memst-control-grid' },
              h('label', { className: 'memst-toggle' },
                h('input', { type: 'checkbox', checked: draft.record, disabled: snapshot.readOnly, onChange: (event) => update('record', event.target.checked) }),
                h('span', null, h('strong', null, 'Record transcript'), h('small', null, 'Keep what is said for later sessions'))),
              h('label', { className: 'memst-toggle' },
                h('input', { type: 'checkbox', checked: draft.fold, disabled: snapshot.live === false || !snapshot.foldAvailable || !draft.record, onChange: (event) => update('fold', event.target.checked) }),
                h('span', null, h('strong', null, 'Fold context'), h('small', null, snapshot.foldAvailable ? 'Summarize finished work while keeping originals' : 'Folding is disabled in the profile'))),
              h('label', { className: 'memst-field' },
                h('span', null, 'Folding policy'),
                h('select', { value: draft.foldPolicy, disabled: snapshot.live === false || !draft.fold, onChange: (event) => update('foldPolicy', event.target.value) },
                  h('option', { value: 'share' }, 'Share of context window'),
                  h('option', { value: 'cost' }, 'When folding pays'),
                  h('option', { value: 'never' }, 'Never remind'))),
              h('label', { className: 'memst-field' },
                h('span', null, 'Remind at (%)'),
                h('input', { type: 'number', min: 1, max: 100, value: Math.round(draft.foldAt * 100), disabled: snapshot.live === false || !draft.fold || draft.foldPolicy !== 'share', onChange: (event) => number('foldAt', Number(event.target.value) / 100) })),
              h('label', { className: 'memst-field' },
                h('span', null, 'Urgent at (%)'),
                h('input', { type: 'number', min: 1, max: 100, value: Math.round(draft.foldUrgentAt * 100), disabled: snapshot.live === false || !draft.fold || draft.foldPolicy !== 'share', onChange: (event) => number('foldUrgentAt', Number(event.target.value) / 100) })),
              h('label', { className: 'memst-field' },
                h('span', null, 'Put output aside after (tokens)'),
                h('input', { type: 'number', min: 0, max: 1000000, step: 100, value: draft.offloadTokens, disabled: snapshot.live === false || !draft.fold, onChange: (event) => number('offloadTokens', event.target.value) }),
                h('small', null, '0 disables output offloading')),
              h('label', { className: 'memst-field' },
                h('span', null, 'Window override (tokens)'),
                h('input', { type: 'number', min: 0, max: 100000000, step: 1000, value: draft.window, disabled: snapshot.live === false, onChange: (event) => number('window', event.target.value) }),
                h('small', null, '0 uses the selected model’s window'))),
            h('div', { className: 'memst-footer' },
              h('span', { className: 'memst-muted' }, `Revision ${snapshot.revision} · Stored in this session’s log`),
              h('button', { className: 'memst-button memst-primary', disabled: busy || snapshot.live === false || !draft.record && draft.fold, onClick: () => save(draft) }, busy ? 'Working…' : 'Save session settings')))));
    }

    const styles = `
      .memst-view{height:100%;min-height:0;overflow:auto;background:var(--dsw-alias-bg-base);color:var(--dsw-alias-label-primary);font-family:var(--dsw-font-family)}
      .memst-view *{box-sizing:border-box}.memst-container{max-width:1080px;margin:0 auto;padding:28px 28px 180px;display:flex;flex-direction:column;gap:16px}
      .memst-header{display:flex;align-items:center;justify-content:space-between;gap:16px}.memst-header h1{margin:0;font-size:24px}.memst-header p{margin:5px 0 0}
      .memst-header-actions{display:flex;align-items:center;gap:10px}.memst-status{padding:4px 9px;border:1px solid var(--dsw-alias-border-l2);border-radius:999px;font-size:12px}
      .memst-status[data-health=degraded],.memst-status[data-health=unavailable]{color:var(--dsw-alias-state-warning)}
      .memst-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}.memst-card{padding:18px;border:1px solid var(--dsw-alias-border-l1);border-radius:12px;background:var(--dsw-alias-bg-layer-2)}
      .memst-card h2{margin:0;font-size:16px}.memst-card-heading{display:flex;align-items:flex-start;justify-content:space-between;gap:12px;margin-bottom:14px}
      .memst-card-heading p{margin:5px 0 0}.memst-muted{color:var(--dsw-alias-label-secondary);font-size:13px}.memst-hint{color:var(--dsw-alias-label-secondary);font-size:12px;line-height:1.5;margin:16px 0 0}
      .memst-review{font-size:12px;padding:3px 8px;border-radius:999px;background:var(--dsw-alias-interactive-bg-hover)}
      .memst-table-wrap{overflow-x:auto}.memst-table{width:100%;border-collapse:collapse;font-size:13px;font-variant-numeric:tabular-nums}
      .memst-table th,.memst-table td{padding:9px 12px;text-align:right;border-bottom:1px solid var(--dsw-alias-border-l1);white-space:nowrap}
      .memst-table th:first-child,.memst-table td:first-child{text-align:left}.memst-table th{color:var(--dsw-alias-label-secondary);font-size:12px;font-weight:500}
      .memst-table tbody tr:last-child td{border-bottom:0}.memst-table td[data-net=negative]{color:var(--dsw-alias-state-warning);font-weight:600}.memst-table td[data-net=positive]{font-weight:600}
      .memst-fleet-summary{display:grid;grid-template-columns:repeat(5,minmax(0,1fr));gap:12px}.memst-fleet-summary .memst-card{padding:12px;display:flex;flex-direction:column;gap:5px}
      .memst-fleet-summary span,.memst-fleet-summary small{color:var(--dsw-alias-label-secondary);font-size:11px}.memst-fleet-summary strong{font-size:20px;font-variant-numeric:tabular-nums}
      .memst-fleet-layout{display:grid;grid-template-columns:minmax(0,1.5fr) minmax(300px,1fr);gap:16px;align-items:start}.memst-fleet-details{display:flex;flex-direction:column;gap:16px}
      .memst-root-agent{max-width:280px;margin:0 auto 28px;position:relative}.memst-root-agent:after{content:'';position:absolute;left:50%;top:100%;height:18px;border-left:1px solid var(--dsw-alias-border-l2)}
      .memst-agent-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px}.memst-agent-card{display:flex;flex-direction:column;gap:6px;min-width:0;padding:11px;text-align:left;border:1px solid var(--dsw-alias-border-l1);border-radius:9px;background:var(--dsw-alias-bg-layer-2);color:var(--dsw-alias-label-primary);cursor:pointer;font:inherit}
      .memst-agent-card:hover{background:var(--dsw-alias-interactive-bg-hover)}.memst-agent-card[data-selected]{border-color:var(--dsw-alias-state-business-primary);box-shadow:0 0 0 1px var(--dsw-alias-state-business-primary)}
      .memst-agent-name{font-size:13px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.memst-agent-meta,.memst-agent-foot{color:var(--dsw-alias-label-secondary);font-size:11px}
      .memst-agent-stats{display:flex;justify-content:space-between;gap:8px;font-size:11px}.memst-agent-stats strong,.memst-fleet-summary strong[data-net],.memst-facts dd[data-net]{font-variant-numeric:tabular-nums}
      [data-net=negative]{color:var(--dsw-alias-state-warning)}.memst-shared-row{display:flex;justify-content:space-between;gap:12px;padding:8px 0;border-bottom:1px solid var(--dsw-alias-border-l1);font-size:13px}.memst-shared-row:last-child{border-bottom:0}
      .memst-meter-label{display:flex;justify-content:space-between;gap:12px;font-size:13px;margin:12px 0 8px}.memst-meter{height:8px;border-radius:999px;overflow:hidden;background:var(--dsw-alias-bg-layer-3)}
      .memst-meter-fill{height:100%;background:var(--dsw-alias-state-business-primary);transition:width .2s}.memst-facts{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;margin:18px 0}
      .memst-facts div{min-width:0}.memst-facts dt{color:var(--dsw-alias-label-secondary);font-size:12px}.memst-facts dd{margin:3px 0 0;font-size:18px;font-weight:600}
      .memst-button{padding:7px 12px;border:1px solid var(--dsw-alias-border-l2);border-radius:8px;background:var(--dsw-specific-input-major);color:var(--dsw-alias-label-primary);cursor:pointer;font:inherit;font-size:13px}
      .memst-button:hover:not(:disabled){background:var(--dsw-alias-interactive-bg-hover)}.memst-button:disabled{opacity:.5;cursor:default}
      .memst-primary{background:var(--dsw-alias-button-primary-fill);color:var(--dsw-alias-label-primary-foreground);border-color:transparent}
      .memst-settings{display:flex;flex-direction:column;gap:16px}.memst-control-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px 24px}
      .memst-toggle{display:flex;align-items:flex-start;gap:10px;padding:10px 0}.memst-toggle input{margin-top:3px}.memst-toggle span{display:flex;flex-direction:column;gap:4px}
      .memst-toggle small,.memst-field small{color:var(--dsw-alias-label-secondary);font-size:12px;line-height:1.4}.memst-field{display:flex;flex-direction:column;gap:7px;font-size:13px}
      .memst-field input,.memst-field select{width:100%;padding:8px 10px;border:1px solid var(--dsw-alias-border-l2);border-radius:8px;background:var(--dsw-specific-input-major);color:var(--dsw-alias-label-primary);font:inherit}
      .memst-footer{display:flex;align-items:center;justify-content:space-between;gap:16px;border-top:1px solid var(--dsw-alias-border-l1);padding-top:16px}
      .memst-notice{padding:10px 12px;border:1px solid var(--dsw-alias-border-l1);border-radius:8px;background:var(--dsw-alias-bg-layer-2);font-size:13px}
      .memst-notice[data-kind=error]{color:var(--dsw-alias-state-warning)}.memst-empty{max-width:600px;margin:80px auto;padding:24px;text-align:center}
      @media(max-width:1100px){.memst-fleet-summary{grid-template-columns:repeat(3,minmax(0,1fr))}.memst-fleet-layout{grid-template-columns:1fr}.memst-agent-grid{grid-template-columns:repeat(2,minmax(0,1fr))}}
      @media(max-width:760px){.memst-container{padding:18px 18px 180px}.memst-grid,.memst-control-grid{grid-template-columns:1fr}.memst-fleet-summary{grid-template-columns:repeat(2,minmax(0,1fr))}.memst-agent-grid{grid-template-columns:1fr}.memst-footer{align-items:flex-start;flex-direction:column}.memst-header{align-items:flex-start}}
    `;

    function apply(ctx) {
      if (typeof document !== 'undefined' && !document.querySelector('style[data-plugin="memst-dsh"]')) {
        const style = document.createElement('style');
        style.dataset.plugin = 'memst-dsh';
        style.textContent = styles;
        document.head.append(style);
      }
      ctx.slots.inject('conversation.view', () => ctx.slots.register({
        name: 'conversation.view',
        id: 'memory',
        order: 35,
        label: 'Memory',
      }, MemoryView));
    }

    return { apply, inject: ['slots'], MemoryView };
  },
});
