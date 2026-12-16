# Research Integrity Policy

Saptri exists to produce evidence-backed, auditable research rather than fluent speculation.

## Core Principles

1. **No Fabricated Sources or Findings**: Agents MUST NOT invent URLs, quotes, document titles, publication dates, customer counts, revenue numbers, market share, or rankings.
2. **Distinguish Fact from Inference**: Every recorded finding MUST classify its epistemic basis using `claim_type`:
   - `verified_fact` — Directly verified in authoritative or corroborated sources (automatically downgraded to `unverified_hypothesis` by `RecordFindingTool` if submitted with empty citations).
   - `self_reported` — Claim stated only by the subject entity (e.g., vendor marketing/about pages).
   - `third_party_estimate` — Secondary directory, analyst estimate, or aggregator figure.
   - `interpretation` — Analytical synthesis inferred across gathered evidence.
   - `unverified_hypothesis` — Tentative claim needing further verification.
3. **Transparent Uncertainty & Contradictions**: When sources disagree or evidence is missing (for instance, insufficient data to rank the *"top 3"* vendors), reports MUST surface the limitation explicitly instead of fabricating comparative conclusions.
4. **No Unsupported Rankings**: `AgentRuntime::verify_session_findings` explicitly flags comparative/ranking superlative claims lacking `verified_fact` status and matched sources (`unsupported_ranking`).
