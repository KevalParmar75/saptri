# Execution Flow

The diagram below traces the actual end-to-end execution of a prompt in `saptri` from terminal input to completion and persistence.

```mermaid
sequenceDiagram
    actor User
    participant CLI as CLI / TUI (crates/cli)
    participant RT as AgentRuntime (crates/runtime)
    participant DB as SqliteStore (crates/storage)
    participant GW as ModelGateway (crates/providers)
    participant Tool as ToolRegistry (crates/tools)

    User->>CLI: Submit prompt or /research topic
    CLI->>RT: run_research() or run_turn()
    opt Deep Research mode or /research
        RT->>GW: generate_plan() (tools disabled)
        GW-->>RT: JSON plan
        RT->>DB: save_plan()
        RT-->>CLI: RuntimeEvent::PlanUpdated
    end
    RT->>DB: append_message(User)
    loop turn in 1..=max_turns
        RT->>RT: Check cancel, time budget, token budget
        RT->>DB: load_messages() -> compact_messages_for_context_with_budget()
        RT->>RT: build_system_prompt_with_tools() (+ current_time_context)
        RT->>GW: stream_complete(req) [wait_for_slot RPM pacing]
        GW-->>CLI: StreamEvent::TextDelta / ReasoningDelta / ToolCallStart
        GW-->>RT: CompletionResponse (blocks + usage + provider_metadata)
        RT->>DB: record_usage() & append_message(Assistant) & save_checkpoint("post_model")
        alt tool_calls is empty
            RT-->>CLI: RuntimeEvent::Completed
        else tool_calls present
            RT->>RT: Check max_tool_calls, max_subagents, duplicate web_search, search_retry_limit
            RT->>CLI: Request approval if policy == Ask
            User-->>CLI: y (once) / a (session) / n (deny)
            par Bounded by Semaphore(max_tool_concurrency)
                alt tool == spawn_subagent
                    RT->>RT: run_subagent() [isolated history, shared SQLite + seen queries]
                else built-in or MCP tool
                    RT->>Tool: execute_observed(ctx, args)
                    Tool-->>RT: ObservedToolOutput (status, duration, result_count, wrapped text)
                end
                RT->>DB: record_tool_execution()
            end
            RT->>RT: Update search retry & duplicate streaks
            RT->>DB: append_message(Tool) & save_checkpoint("post_tools")
        end
    end
```

## Runtime Event Bridge

The TUI and plain REPL are completely decoupled from `AgentRuntime` via `tokio::sync::mpsc::UnboundedSender<RuntimeEvent>`:
- **Streaming deltas**: `ModelDelta`, `ReasoningDelta`, `ToolCallStart`.
- **Lifecycle**: `TurnStarted`, `PlanUpdated`, `ToolCallRequested`, `ToolObserved`, `ToolExecutionFinished`, `SourcesUpdated`, `Usage`, `Warning`, `Completed`, `Cancelled`.
- **Approvals**: `TuiApprovalHandler` sends a `oneshot` channel via `UiEvent::ApprovalRequested` and awaits the modal dialog's `ApprovalDecision`, preserving async non-blocking rendering.
