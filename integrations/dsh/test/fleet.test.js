import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildFleet } from '../fleet.js';

const usage = (tokens) => ({ inputTokens: 1, outputTokens: 2, totalTokens: tokens, cacheReadTokens: tokens - 3 });

test('fleet aggregates root and subagent memory metrics and isolates trace errors', async () => {
  const rootEvents = [
    { type: 'assistant/message', time: 10, data: { usage: usage(100) } },
    { type: 'assistant/message', time: 20, data: { usage: usage(200) } },
    { type: 'request/context', time: 20, data: { contextWindow: 1000 } },
    { type: 'tool/call', time: 21, data: { callId: 'r1', name: 'memory_read' } },
    { type: 'tool/result', time: 22, data: { message: { toolCallId: 'r1', isError: false } } },
    { type: 'subagent/catalog', time: 30, data: { childId: 'child-a', name: 'research-a' } },
    { type: 'subagent/catalog', time: 31, data: { childId: 'child-b', name: 'research-b' } },
  ];
  const childEvents = [
    { type: 'assistant/message', time: 40, data: { usage: usage(300) } },
    { type: 'tool/call', time: 41, data: { callId: 'w1', name: 'memory_update' } },
    { type: 'tool/result', time: 42, data: { message: { toolCallId: 'w1', isError: true } } },
  ];
  const statuses = {
    root: { messages: 4, shown_tokens: 500, folds: 0, offloaded: 1, outputs: [{ original_tokens: 100, preview_tokens: 50, recovered_tokens: 150, net_tokens: -100, recovery_calls: 1 }] },
    'child-a': { messages: 3, shown_tokens: 300, folds: 0, offloaded: 2, outputs: [{ original_tokens: 2000, preview_tokens: 100, recovered_tokens: 500, net_tokens: 1400, recovery_calls: 2, preview_recovered: true }] },
    'child-b': { messages: 2, shown_tokens: 200, folds: 0, offloaded: 0, outputs: [] },
  };
  const fleet = await buildFleet('root', {
    readSession: async (id) => {
      if (id === 'child-b') throw new Error('corrupt trace');
      return { session: { createdAt: 1 }, events: id === 'root' ? rootEvents : childEvents };
    },
    contextStatus: async (id) => statuses[id],
    memoryStatus: async () => ({ owner: 'alice', notes: 6 }),
    live: (id) => id === 'root',
  });
  assert.equal(fleet.agents.length, 3);
  assert.equal(fleet.agents[0].label, 'Lead');
  assert.equal(fleet.agents[0].modelCalls, 2);
  assert.equal(fleet.agents[0].modelTokens, 300);
  assert.equal(fleet.agents[0].peakTokens, 200);
  assert.equal(fleet.agents[0].contextWindow, 1000);
  assert.equal(fleet.agents[0].memoryReads, 1);
  assert.equal(fleet.agents[1].memoryWrites, 1);
  assert.equal(fleet.agents[1].memoryErrors, 1);
  assert.equal(fleet.agents[2].traceError, 'corrupt trace');
  assert.equal(fleet.totals.agents, 3);
  assert.equal(fleet.totals.live, 1);
  assert.equal(fleet.totals.offloaded, 3);
  assert.equal(fleet.totals.netTokens, 1300);
  assert.equal(fleet.totals.negativeOutputs, 1);
  assert.equal(fleet.totals.previewsCollapsed, 1);
  assert.equal(fleet.totals.traceErrors, 1);
  assert.equal(fleet.memory.owner, 'alice');
});
