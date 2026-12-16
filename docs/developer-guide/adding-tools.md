# Adding Tools

All agent tools live in [crates/tools/src/lib.rs](../../crates/tools/src/lib.rs) (or external MCP servers in `crates/mcp`).

## Implementing the `Tool` Trait

```rust
use async_trait::async_trait;
use saptri_core::{Result, ToolApprovalPolicy};
use saptri_tools::{ObservedToolOutput, Tool, ToolContext, ToolOutput};
use serde_json::{json, Value};

struct MyCustomTool;

#[async_trait]
impl Tool for MyCustomTool {
    fn name(&self) -> &str {
        "my_custom_tool"
    }

    fn description(&self) -> &str {
        "Concise description shown to the model."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "target": { "type": "string" }
            },
            "required": ["target"]
        })
    }

    fn default_policy(&self) -> ToolApprovalPolicy {
        ToolApprovalPolicy::Ask // Use Allow only for read-only/safe internal actions
    }

    fn is_sensitive(&self) -> bool {
        false // Set true if session-wide approval ('a') must never bypass per-call confirmation
    }

    async fn execute(&self, ctx: &ToolContext, input: Value) -> Result<ToolOutput> {
        Ok(self.execute_observed(ctx, input).await?.output)
    }

    async fn execute_observed(
        &self,
        _ctx: &ToolContext,
        input: Value,
    ) -> Result<ObservedToolOutput> {
        // Implement logic; wrap external data with saptri_core::wrap_untrusted_source().
        Ok(ObservedToolOutput {
            output: ToolOutput { content: "done".into(), is_error: false },
            status_label: "SUCCESS".into(),
            provider_used: None,
            result_count: Some(1),
            error_detail: None,
        })
    }
}
```

## Registration & Security Rules

1. **Register in `ToolRegistry::with_worker_and_project`**: Call `reg.register(Arc::new(MyCustomTool));`.
2. **Never expose credentials**: Tools receive `ToolContext` (`workspace_root`, `session_id`, `store`)—never `CredentialVault`. If spawning subprocesses, call `scrub_sensitive_env(&mut cmd)`.
3. **Wrap untrusted external outputs**: Any text fetched from external URLs, search APIs, or external tools MUST pass through `saptri_core::wrap_untrusted_source(source_label, content)`.
4. **Update UI grouping (optional)**: Map your tool name inside `ActivityGroup::from_tool` (`crates/cli/src/ui/app.rs`) so it groups cleanly in the TUI activity pane.
