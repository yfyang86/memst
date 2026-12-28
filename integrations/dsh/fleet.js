const READ_TOOLS = new Set(['memory_read', 'memory_search', 'memory_get']);
const WRITE_TOOLS = new Set(['memory_write', 'memory_update']);

function analyzeEvents(events) {
  const usage = { calls: 0, tokens: 0, peak: 0, window: 0 };
  const memory = { reads: 0, writes: 0, errors: 0 };
  let first = 0;
  let last = 0;
  const calls = new Map();
  for (const event of events) {
    if (event.type === 'tool/call') calls.set(event.data?.callId, event.data?.name ?? '');
  }
  for (const event of events) {
    if (event.type === 'assistant/message') {
      const value = event.data?.usage;
      if (!value) continue;
      usage.calls += 1;
      usage.tokens += value.totalTokens ?? 0;
      usage.peak = Math.max(usage.peak, value.totalTokens ?? 0);
    } else if (event.type === 'request/context') {
      usage.window = event.data?.contextWindow ?? usage.window;
    } else if (event.type === 'tool/call') {
      const name = event.data?.name ?? '';
      if (READ_TOOLS.has(name)) memory.reads += 1;
      if (WRITE_TOOLS.has(name)) memory.writes += 1;
    } else if (event.type === 'tool/result') {
      const message = event.data?.message;
      const name = calls.get(message?.toolCallId) ?? '';
      if (message?.isError && name.startsWith('memory_')) memory.errors += 1;
    }
    if (Number.isFinite(event.time)) {
      if (!first || event.time < first) first = event.time;
      last = Math.max(last, event.time);
    }
  }
  return { usage, memory, first, last };
}

function errorText(error) {
  return error instanceof Error ? error.message : String(error);
}

export async function buildFleet(sessionId, deps) {
  const agents = [];
  const visited = new Set();
  const visit = async (id, parent, label) => {
    if (visited.has(id)) return;
    visited.add(id);
    let snapshot;
    let traceError;
    try {
      snapshot = await deps.readSession(id);
    } catch (error) {
      traceError = errorText(error);
    }
    const events = snapshot?.events ?? [];
    const analysis = analyzeEvents(events);
    let archive;
    let archiveError;
    try {
      archive = await deps.contextStatus(id);
    } catch (error) {
      archiveError = errorText(error);
    }
    const outputs = archive?.outputs ?? [];
    const agent = {
      id,
      parent,
      label: label ?? 'Lead',
      live: deps.live(id),
      traceError,
      archiveError,
      modelCalls: analysis.usage.calls,
      modelTokens: analysis.usage.tokens,
      peakTokens: analysis.usage.peak,
      contextWindow: analysis.usage.window,
      durationMs: analysis.last && analysis.first ? analysis.last - analysis.first : 0,
      memoryReads: analysis.memory.reads,
      memoryWrites: analysis.memory.writes,
      memoryErrors: analysis.memory.errors,
      archiveMessages: archive?.messages ?? 0,
      archiveTokens: archive?.shown_tokens ?? 0,
      folds: archive?.folds ?? 0,
      offloaded: archive?.offloaded ?? 0,
      originalTokens: outputs.reduce((sum, output) => sum + (output.original_tokens ?? 0), 0),
      previewTokens: outputs.reduce((sum, output) => sum + (output.preview_tokens ?? 0), 0),
      recoveredTokens: outputs.reduce((sum, output) => sum + (output.recovered_tokens ?? 0), 0),
      netTokens: outputs.reduce((sum, output) => sum + (output.net_tokens ?? 0), 0),
      recoveryCalls: outputs.reduce((sum, output) => sum + (output.recovery_calls ?? 0), 0),
      negativeOutputs: outputs.filter((output) => (output.net_tokens ?? 0) < 0).length,
      previewsCollapsed: outputs.filter((output) => output.preview_recovered).length,
    };
    agents.push(agent);
    for (const event of events) {
      if (event.type === 'subagent/catalog' && event.data?.childId) await visit(String(event.data.childId), id, String(event.data.name ?? event.data.label ?? 'Subagent'));
    }
  };
  await visit(String(sessionId), undefined, 'Lead');
  const totals = agents.reduce((sum, agent) => ({
    agents: agents.length,
    live: agents.filter((agent) => agent.live).length,
    modelCalls: sum.modelCalls + agent.modelCalls,
    modelTokens: sum.modelTokens + agent.modelTokens,
    archiveMessages: sum.archiveMessages + agent.archiveMessages,
    archiveTokens: sum.archiveTokens + agent.archiveTokens,
    memoryReads: sum.memoryReads + agent.memoryReads,
    memoryWrites: sum.memoryWrites + agent.memoryWrites,
    memoryErrors: sum.memoryErrors + agent.memoryErrors,
    offloaded: sum.offloaded + agent.offloaded,
    originalTokens: sum.originalTokens + agent.originalTokens,
    previewTokens: sum.previewTokens + agent.previewTokens,
    recoveredTokens: sum.recoveredTokens + agent.recoveredTokens,
    netTokens: sum.netTokens + agent.netTokens,
    recoveryCalls: sum.recoveryCalls + agent.recoveryCalls,
    negativeOutputs: sum.negativeOutputs + agent.negativeOutputs,
    previewsCollapsed: sum.previewsCollapsed + agent.previewsCollapsed,
    traceErrors: sum.traceErrors + Number(Boolean(agent.traceError || agent.archiveError)),
  }), {
    agents: 0, live: 0, modelCalls: 0, modelTokens: 0, archiveMessages: 0, archiveTokens: 0, memoryReads: 0, memoryWrites: 0, memoryErrors: 0,
    offloaded: 0, originalTokens: 0, previewTokens: 0, recoveredTokens: 0, netTokens: 0, recoveryCalls: 0, negativeOutputs: 0, previewsCollapsed: 0, traceErrors: 0,
  });
  return { rootId: String(sessionId), agents, totals, memory: await deps.memoryStatus() };
}
