# ADR 0001: Integrate pi over RPC, not through a PTY

- **Status:** Superseded by ADR 0014 (console-only sessions; originally accepted in v1.0)

## Context

hive runs pi agents in long-lived sessions and needs structured messages, tool calls, session
state and blocking questions. Driving pi through a terminal emulator would require screen scraping
and would couple the UI to pi's terminal rendering.

## Decision

Integrate pi via its official `pi --mode rpc` JSONL interface over stdin/stdout: typed commands,
events, response correlation by `id`, and native rendering of messages/tool cards/prompts in the
GUI. `hive-pi` owns spawning, transport framing, commands/events and state mapping. Agent output is
never parsed from a PTY screen.

## Consequences

- Messages, tool calls, status and `extension_ui_request` prompts are first-class structured data.
- The set of supported pi commands is explicitly whitelisted; changing pi RPC is a contract change
  covered by fake-pi tests.
- A terminal emulator is not needed for agents; a terminal is only provided for the manual shell
  tab (ADR 0003/0010).
