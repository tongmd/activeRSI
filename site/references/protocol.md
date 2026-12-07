# activeRSI protocol

Initialize once with `activersi --workspace <private-dir> init`. All examples below assume `ACTIVERSI_WORKSPACE` points to that directory. Local state lives in `activersi.redb`; `harness/AGENT.md` is the active, human-readable mirror. Do not hand-edit the mirror. Keep legacy Python workspaces separate.

```sh
activersi observe --kind correction --text 'Keep review summaries brief; preserve scope.'
activersi dream > dream.json
activersi propose < proposal.json
activersi wake
activersi feedback --hypothesis hyp-1 --decision answer --text 'Use fewer headings, not fewer tasks.'
```

`proposal.json` is an envelope with `snapshot_sha256` from `dream.json` and `proposal` matching the returned `response_contract`. The proposal includes a complete `candidate_harness`, `candidate_policy` (`question_budget` 0–5, `interruption_weight` 0–10, and `minimum_value` 0–1), evidence-bound hypotheses, competing alternatives and a probe per hypothesis. `wake` only returns questions above `minimum_value`, ranked by information gain minus weighted interruption cost. It does not send them.

Run a separate evaluator against baseline and candidate under identical budgets. The trusted Python helper `scripts/evaluate.py` in the repository can run paired tests without dependencies. The report format is:

```json
{
  "status": "completed",
  "baseline_sha256": "<64 lowercase hex characters>",
  "candidate_sha256": "<64 lowercase hex characters>",
  "evaluator": "independent-task-replay",
  "risk": "low",
  "cases": [
    {"id":"A","split":"heldout","baseline_pass":false,"candidate_pass":true,"safety_violation":false},
    {"id":"B","split":"heldout","baseline_pass":true,"candidate_pass":true,"safety_violation":false},
    {"id":"C","split":"heldout","baseline_pass":true,"candidate_pass":true,"safety_violation":false}
  ]
}
```

Use `activersi gate --cycle dream-1 --report report.json`, then `activersi promote --cycle dream-1 --report report.json` only when eligible and authorized. Use `--candidate <file>` instead of a cycle for separately evaluated harness bytes. Add `--user-approved` only after actual user approval for high-risk changes. Credentials, privacy, communication, money, safety and irreversible actions require high-risk classification. Use `activersi rollback --revision <id>` to restore exact stored bytes. Canon sync is separate and opt-in; rollback restores the local harness only, not external Canon rules.
