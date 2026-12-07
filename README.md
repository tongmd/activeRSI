# activeRSI

Active requirement discovery and recursive self-improvement for personal agents.

![activeRSI v0.3.0](site/activersi-banner.png)

## Install v0.3.0

On macOS or Linux with Rust 1.85+, build from this checkout and initialize a **new**, private workspace:

```sh
cargo install --path crates/activersi --locked
export ACTIVERSI_WORKSPACE="$HOME/.activersi/workspace"
activersi init
activersi install --targets all --dry-run
activersi install --targets all
```

Use `--workspace <dir>` instead of the environment variable if preferred. The installer recognizes `dsh`, `codex`, `claude`, `antigravity`, `opencode`, and `cursor` (or a comma-separated list). It backs up changed files in `~/.activersi/backups/`. Add `--no-mcp` for skill-only configuration outside DSH. Restart your host after configuring it.

| Distribution | Command |
|---|---|
| Agent Skills CLI (skill files) | `npx skills add tongmd/activeRSI` |
| Claude Code | `/plugin marketplace add tongmd/activeRSI` then `/plugin install active-rsi@tongmd-activersi` |
| DeepSeek Harness | `activersi install --targets dsh` |
| Any MCP client (stdio) | `activersi --workspace <dir> mcp` |
| Local MCP client (Streamable HTTP) | `activersi --workspace <dir> mcp --http 127.0.0.1:8765`, then connect to `/mcp` |

Marketplace commands expose the v0.3.0 files after the release is pushed; they do not install the Rust binary. Prefer stdio. The optional HTTP listener is stateless and loopback-only, with no SSE stream or multi-user authentication; do not proxy it onto a network or enable it on a shared machine. Claude's session hint is off by default (`ACTIVERSI_SESSION_HINT=1` enables it).

## Rust workflow

```sh
activersi observe --kind correction --text 'Put priorities first without dropping tasks.'
activersi dream --prepare-only > dream.json
# Ask your host to write proposal.json using the returned snapshot and contract.
activersi propose < proposal.json
activersi wake
activersi status
```

Use the workflow and report schema in the [active-rsi skill](skills/active-rsi/SKILL.md). For an independent evaluator report, run `activersi gate --cycle <dream-id> --report results.json`, followed by `activersi promote --cycle <dream-id> --report results.json` when eligible and authorized. Pass `--user-approved` only for actual user approval. Restore exact bytes with `activersi rollback --revision <revision-id>`. The MCP equivalents include rollback via `activersi_promote` with only `revision` and the active resource `activersi://harness/active`.

One private socket service per workspace shares the redb writer across independent CLI and MCP processes and exits after five idle minutes. Its bounded queue rejects overload explicitly; if a response is interrupted, inspect status before retrying. ArcSwap publishes committed snapshots without reader locks. The database is authoritative and the service refreshes the `harness/AGENT.md` mirror if needed on restart. Do not edit the mirror directly. Rust and legacy Python workspaces are separate; initialization never overwrites an existing Python workspace.

Canon is opt-in: set `CANON_URL` or pass `--sync-canon` for `http://127.0.0.1:19504`. If needed, use `CANON_TOKEN` or `CANON_TOKEN_FILE`. Only `promote --user-approved --canon-rules <file>` submits separately approved, durable preference rules (`text`, `evidence`, `scope`, optional `project`, `condition`, `rule_id`). Submissions have deterministic idempotency keys. Canon failures never undo the local promotion, and local rollback does not modify Canon.

## Concurrency benchmark

`activersi bench-concurrency`, Apple M1 Pro (8 CPU cores), macOS 26.3.1, release build, 64 reader threads + 16 writer threads × 48 rounds. This is an in-process workspace stress test, not MCP round-trip latency or a benchmark of agent learning quality. Write percentiles include queue/commit time, excluding stale rejections and no-op wakes; read latency samples every 16th snapshot read.

| Operation | ops/s | p50 (µs) | p95 (µs) | p99 (µs) |
|---|---:|---:|---:|---:|
| Snapshot reads | 89,433,777 | 0.042 | 0.083 | 0.125 |
| Committed writes | 717 | 9,986.459 | 26,003.708 | 50,916.458 |

**Verified:** zero lost or duplicate observations, 708 stale proposals rejected, 12 revision hashes checked, and state recovered after reopening redb.

A personal agent should discover what would help its user next. activeRSI gives it a wake–sleep loop: learn from real interactions, dream about unmet needs, test changes to its behavior, and improve the way it discovers requirements in the next cycle.

Consider a user who repeatedly rewrites a daily plan on their phone. They may need a compact layout, clearer priorities, or fewer commitments. The agent forms competing hypotheses and chooses a useful question or reversible trial. During sleep it revisits those outcomes, develops a better planning workflow, and changes how it will recognize similar needs next time.

## The loop

```mermaid
flowchart LR
    A[Wake: requests and outcomes] --> B[Competing requirement hypotheses]
    B --> C[Choose a low-burden probe]
    C --> D[Real user feedback]
    D --> E[Dream: revise task and discovery policies]
    E --> F[Evaluate under equal budgets]
    F --> G[Promote or keep current harness]
    G --> A
```

The task policy controls how the agent works. The discovery policy controls which questions it asks and how it searches for useful improvements. Both travel in the versioned harness, so an accepted discovery-policy change affects the next cycle. A dream produces hypotheses and candidate behavior; waking interactions provide the user feedback.

## DeepSeek Harness plugin

Use activeRSI directly inside DeepSeek Harness with native tools, `/activersi` commands, and a live operational harness. Dreaming reuses the host's selected model: prepare a requirement-discovery context, generate a proposal, validate it, and ask the user a useful question. Evaluated promotions are loaded on the next turn.

See [plugin setup and commands](plugins/dsh/README.md). The plugin targets DSH 0.2.1-rc.5 and falls back to Python when needed.

## Legacy Python quick start

Python 3.10+ on Linux or macOS. The runtime uses the Python standard library.

```bash
git clone https://github.com/tongmd/activeRSI.git
cd activeRSI
python3 -m pip install -e .
python3 -m unittest discover -s tests -v
python3 examples/demo.py  # complete offline cycle, including evaluation and rollback

python3 -m activersi --workspace .workspace init
python3 -m activersi --workspace .workspace observe \
  --kind correction --text "I keep rewriting this plan before I can use it on my phone."
python3 -m activersi --workspace .workspace dream --demo
python3 -m activersi --workspace .workspace wake
python3 -m activersi --workspace .workspace status
```

`--demo` runs a deterministic synthetic example without a model or network connection. It demonstrates the lifecycle; its generated needs and feedback remain labeled synthetic.

Use the hypothesis ID returned by `wake` to record a response:

```bash
python3 -m activersi --workspace .workspace feedback \
  --hypothesis HYPOTHESIS_ID --decision accept \
  --text "Keep all tasks; make the plan easier to scan."
```

`wake` dequeues the selected probes and marks them as offered; it does not send them. Use `status` for read-only inspection.

For real interactions, the host records the user's actual response. `answer` records a reply without asserting confirmation; `reject` rejects the hypothesis. Feedback does not automatically activate a candidate.

## Connect a personal agent

Load the workspace's `harness/AGENT.md` into your host agent's instructions. Feed authorized requests, corrections, and outcomes through `observe`. Call `wake` when a useful question can fit the interaction, and return actual feedback. Run `dream` at an idle point or through your existing scheduler.

A model adapter is a command receiving one JSON request on stdin and returning one JSON proposal on stdout. Configure its argument list at initialization:

```bash
python3 -m activersi --workspace /path/to/workspace init \
  --adapter-command '["python3", "/absolute/path/to/adapter.py"]' \
  --timeout 90
python3 -m activersi --workspace /path/to/workspace dream
```

A ready-to-use chat-completions adapter is included:

```bash
export ACTIVERSI_API_URL=http://localhost:8000/v1/chat/completions
export ACTIVERSI_MODEL=your-served-model
# Set ACTIVERSI_API_KEY in the environment if your provider requires one.
python3 -m activersi --workspace .workspace-model init \
  --adapter-command "[\"python3\", \"$PWD/examples/openai_adapter.py\"]"
```

The endpoint must support chat completions and JSON-object responses. The example uses your configured service; the offline demo never calls it. Add observations before running `dream` in this new workspace.

The request contains current task and discovery policies, observations, previous hypotheses, actual feedback, and the response contract. The response supplies competing hypotheses, observation references, probes with estimated information gain and interruption cost, a candidate harness, and a candidate discovery policy. Probe values are estimates used for ranking, not measured user satisfaction.

Adapter commands run with your local permissions. Configure a trusted adapter and keep API keys in its environment. The runtime invokes one bounded proposal call per dream and does not execute generated code or send messages. Workspaces are local and private by default; model adapters receive their scoped observations. Keep workspaces outside public source control.

## Evaluate, promote, roll back

Keep evaluation cases separate from the proposal input. An evaluator receives a baseline or candidate harness, a case, and a fixed budget. It must actually run the task and return its measured outcome. The runner executes both versions, validates responses, and writes a hash-bound report.

```bash
python3 scripts/evaluate.py --root .workspace \
  --candidate .workspace/cycles/DREAM_ID/candidate.md \
  --cases /path/to/cases.json \
  --command '["python3", "/absolute/path/to/evaluator.py"]' \
  --output /path/to/results.json --risk low

python3 scripts/active_rsi.py --root .workspace gate \
  --candidate .workspace/cycles/DREAM_ID/candidate.md --report /path/to/results.json
python3 scripts/active_rsi.py --root .workspace promote \
  --candidate .workspace/cycles/DREAM_ID/candidate.md --report /path/to/results.json
python3 scripts/active_rsi.py --root .workspace rollback --revision REVISION_ID
```

`--risk low` is appropriate for scoped, reversible behavior changes such as the tutorial. Other changes default to high risk. The runner also rejects an increase in reported questions or cost for any case; cost units are defined by your evaluator. Each task gets the same timeout, question limit, and cost limit.

The gate requires at least three distinct held-out cases, an improvement, no task regressions, and no reported safety violations. A promoted harness is loaded in subsequent cycles. Revisions support rollback. High-risk adaptations require actual user authorization before passing `--user-approved`.

The evaluator defines what success means. Use independent task checks, separate proposal and evaluation processes, and measure task success alongside repeated corrections, interruptions, latency, and cost. The deterministic example checks plumbing only. Testing whether the discovery process improves across new tasks and users remains an empirical research question.

## Project structure

| Path | Purpose |
|---|---|
| `crates/activersi/` | Rust workspace service, CLI, MCP, installer and benchmark |
| `activersi/` | Legacy Python wake/sleep runtime and CLI |
| `skills/active-rsi/` | Canonical Agent Skills distribution |
| `site/` | Bilingual static showcase and Playwright verification |
| `examples/` | Adapter and runnable synthetic examples |
| `scripts/evaluate.py` | Execute baseline and candidate evaluations |
| `scripts/active_rsi.py` | Hash-bound promotion, revisions, rollback |
| `harness/AGENT.md` | Readable starting task and discovery instructions |
| `SKILL.md` | Integration instructions for agent hosts |
| `tests/` | Runtime, evaluator, and revision tests |

See [evaluation protocol](references/protocol.md) for report fields. Contributions should include a reproducible scenario, behavioral tests, and a clear account of which loop component changes. Run the test suite before opening a pull request.

## Related projects

The [Awesome RSI](https://github.com/lobehub/awesome-rsi) catalog connects several useful implementation patterns:

- [autoresearch](https://github.com/karpathy/autoresearch): bounded experiments with a fixed evaluation setup.
- [HyperAgents](https://github.com/facebookresearch/HyperAgents): a task agent and an improvable meta-agent.
- [Hermes Agent](https://github.com/NousResearch/hermes-agent): a personal-agent runtime with skills and scheduled work.

activeRSI applies these ideas to discovering user requirements and improving the discovery process itself.

MIT License · [Tong Zhang](https://stonezhang.com/)
