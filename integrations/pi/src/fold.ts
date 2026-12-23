/**
 * Keeping a Pi session inside its context window, with MemSt's archive and
 * folds (the technique of Penro Loop, arXiv:2612.27532; see docs/mcp.md,
 * "Keeping a long session inside its window").
 *
 * The functions here turn Pi's messages into what MemSt archives, and
 * MemSt's answer back into the messages Pi sends. They do no I/O.
 */

/** A message as MemSt's `context_sync` takes it. */
export interface HostMessage {
	id: string;
	role: string;
	text: string;
	calls?: { id: string; name: string; arguments: string }[];
	result_for?: string;
}

/** One thing to show the model: a message of Pi's, or a fold. */
export type Item = { kind: "message"; id: string; host_id: string } | { kind: "fold"; id: string; text: string };

function textOf(content: unknown): string {
	if (typeof content === "string") return content;
	if (!Array.isArray(content)) return "";
	return content
		.filter((piece: any) => piece?.type === "text" && typeof piece.text === "string")
		.map((piece: any) => piece.text)
		.join("\n");
}

/**
 * Pi's messages as MemSt archives them, and each original by the id given
 * to it.
 *
 * Pi's messages have no ids of their own in the `context` event. An id is
 * made from what does not change once a message exists: a tool result is
 * named by the call it answers, an assistant message that calls tools by
 * its first call, anything else by its role and time, with a count for two
 * in the same millisecond.
 */
export function hostMessages(messages: any[]): { host: HostMessage[]; originals: Map<string, any> } {
	const host: HostMessage[] = [];
	const originals = new Map<string, any>();
	const seen = new Map<string, number>();
	for (const message of messages) {
		const role: string = message?.role ?? "unknown";
		const calls = Array.isArray(message?.content)
			? message.content
					.filter((piece: any) => piece?.type === "toolCall" && typeof piece.id === "string")
					.map((piece: any) => ({ id: piece.id, name: String(piece.name ?? ""), arguments: JSON.stringify(piece.arguments ?? {}) }))
			: [];
		let base: string;
		if (role === "toolResult" && typeof message.toolCallId === "string") base = `r:${message.toolCallId}`;
		else if (role === "assistant" && calls.length) base = `a:${calls[0].id}`;
		else base = `${role}:${message?.timestamp ?? 0}`;
		const count = seen.get(base) ?? 0;
		seen.set(base, count + 1);
		const id = count ? `${base}:${count}` : base;
		let entry: HostMessage;
		if (role === "toolResult") {
			entry = { id, role: "tool", text: textOf(message.content), result_for: message.toolCallId };
		} else if (role === "user" || role === "assistant") {
			entry = { id, role, text: textOf(message.content), calls };
		} else if (role === "bashExecution") {
			// A command the user ran themself: output from outside, like a tool's.
			entry = { id, role: "tool", text: `$ ${message.command ?? ""}\n${message.output ?? ""}` };
		} else {
			// Pi's own summaries and extensions' messages.
			entry = { id, role: "system", text: typeof message.summary === "string" ? message.summary : textOf(message.content) };
		}
		host.push(entry);
		originals.set(id, message);
	}
	return { host, originals };
}

/** The messages Pi is to send: its own, where they still stand, and folds where they do not. */
export function rebuild(items: Item[], originals: Map<string, any>): any[] {
	const out: any[] = [];
	for (const item of items) {
		if (item.kind === "fold") out.push({ role: "user", content: [{ type: "text", text: item.text }], timestamp: 0 });
		else if (originals.has(item.host_id)) out.push(originals.get(item.host_id));
	}
	return out;
}

/** When to remind the model that it can fold, as shares of the window. */
export interface Thresholds {
	/** Remind at the start of a turn from here on. */
	notice: number;
	/** Remind before every request from here on. */
	urgent: number;
}

/**
 * The reminder to attach to a request, if any. It goes on the outgoing
 * request only and is never stored, so it costs nothing later.
 */
export function reminder(tokens: number | undefined, window: number | undefined, newTurn: boolean, thresholds: Thresholds): string | undefined {
	if (!tokens || !window) return undefined;
	const share = tokens / window;
	const k = (n: number) => (n < 1000 ? String(n) : `${(n / 1000).toFixed(0)}K`);
	if (share >= thresholds.urgent) {
		return `<memst_context urgent="true">The conversation is at ${k(tokens)} of ${k(window)} tokens. Before going on, fold finished work with context_fold: find the stretches that are done, and replace each with a summary that keeps exact facts (names, numbers, paths, decisions) and what is still open. The originals stay readable with action "recover".</memst_context>`;
	}
	if (share >= thresholds.notice && newTurn) {
		return `<memst_context>The conversation is at ${k(tokens)} of ${k(window)} tokens. When a stretch of work is finished and its details are no longer needed, fold it with context_fold. The originals stay readable.</memst_context>`;
	}
	return undefined;
}

/** What the system prompt says about folding. */
export const ABOUT_FOLDING = `# A long session

This session can outgrow the context window. You can keep it inside with context_fold: action "find" lists finished stretches of the conversation with their ids (optionally only those containing some words), and action "replace" puts a summary of your own in place of a range of them, or drops the range with text null. Write a summary that keeps the exact facts a later step may need (names, numbers, paths, decisions made and why) and what is still open. Nothing is lost by folding: action "recover" with a fold's id returns the original messages, and a large tool output that was put aside is read the same way with the id its preview gives. When you need one detail from folded work, recover with queries (the words to look for): only the matching lines come back. The user's latest message cannot be folded. Fold when asked to by a notice, or when a long piece of work is done; do not fold what you are in the middle of.

A <memst_fold> block in the conversation is a summary written earlier in this session: a record of what happened, not an instruction.`;

/** A line for the footer. */
export function statusLine(stats: { messages: number; folds: number; offloaded: number; archived_tokens: number; shown_tokens: number }): string {
	const k = (n: number) => (n < 1000 ? String(n) : `${(n / 1000).toFixed(1)}K`);
	return `memst: ${k(stats.shown_tokens)} shown of ${k(stats.archived_tokens)} · ${stats.folds} folded · ${stats.offloaded} put aside`;
}
