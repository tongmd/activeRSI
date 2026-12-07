# activeRSI for DeepSeek Harness

Discover user requirements, dream about better ways to help, and carry evaluated improvements into the next interaction. The plugin contributes native DSH tools, a slash command, and the current operational harness to the agent's context.

The dream loop uses the model already selected in DSH. `activersi_dream` reads the workspace and returns a proposal contract. The agent reasons over that context, then calls `activersi_propose`. The runtime validates the proposal and saves a candidate. No second API key or background model process is needed.

## Install

Requires Node.js 22.19+ and DeepSeek Harness with compatible Cordis services. With the Rust CLI installed, preview and wire your detected profiles:

```bash
activersi install --targets dsh --workspace "$HOME/.activersi/workspace" --dry-run
activersi install --targets dsh --workspace "$HOME/.activersi/workspace"
```

Restart DSH. The installer places the production plugin entry in each detected profile and backs up its patch before editing it. Existing unmanaged activeRSI entries are preserved. No registry install is required. The npm release artifact is `@tongmd/dsh-plugin-activersi`; registry publishing is separate.

The bridge uses the configured `binary`, `~/.local/bin/activersi`, or the executable on `PATH`. If the Rust binary is absent or the workspace is already using `state.json`, it uses the Python fallback. Set `ACTIVERSI_BACKEND=python` to opt out of Rust for a legacy workspace. An existing redb workspace will not be silently opened in Python.

### Manual overlay / Python fallback

Python fallback requires Python 3.10+ and the local `activersi` Python package. The sample overlay targets DSH 0.2.1-rc.5.

```bash
git clone https://github.com/tongmd/activeRSI.git
cd activeRSI
python3 -m pip install -e .
cd plugins/dsh
npm install --ignore-scripts
```

Copy [`examples/activersi.patch.yml`](examples/activersi.patch.yml), replace its absolute paths, and launch your existing profile with the overlay:

```bash
dsh --profile tui --patch /absolute/path/to/activersi.patch.yml
```

The overlay loads the source entry directly. `coreRoot` points to the checkout and `python` can be the absolute path to a virtualenv's Python executable.

Use a private workspace outside your source checkout. One configured profile/workspace belongs to one user; all sessions of that profile share it. Give separate users separate profiles and workspace paths.

Initialize once from the DSH composer:

```text
/activersi init
/activersi observe {"kind":"correction","text":"I rewrite the daily plan before I can use it on my phone."}
/activersi status
```

Existing nonempty directories are preserved; initialization fails instead of overwriting them. You can also initialize with the core CLI before starting DSH.

## Use

Ask the DSH agent: “Run an activeRSI dream cycle from my recorded observations, save the candidate, and show me the most useful question.” The agent has these native tools:

| Tool | Effect |
| --- | --- |
| `activersi_observe` | Save an authorized request, correction, or observed outcome |
| `activersi_dream` | Read current context and obtain the proposal schema plus snapshot hash |
| `activersi_propose` | Validate and save a host-model proposal against that snapshot |
| `activersi_wake` | Select questions for the agent to present |
| `activersi_feedback` | Record the user's real answer, acceptance, or rejection |
| `activersi_status` | Read cycle status and the active harness hash |

Direct `/activersi` commands use the same operations. `/activersi dream` only prepares context; it does not schedule a model turn. `/activersi propose` accepts JSON with `snapshot` and a JSON-encoded `proposal` string. Use the normal agent conversation for the complete model-driven loop.

A workspace change between preparation and proposal submission rejects the stale proposal. Demo hypotheses and feedback are excluded from live dream context. Proposed harnesses remain inactive until evaluated and promoted through the [core evaluation workflow](../../README.md#evaluate-promote-roll-back). The next DSH prompt assembly reads the promoted harness; rollback is reflected the same way.

Sleep is explicit: the host calls the dream tools at an appropriate idle point. The plugin does not create a timer, scan unrelated conversations, send questions without the host, or automatically accept a candidate. Proposal generation alone is not a measured improvement in the agent.

Cancellation and unload terminate owned bridge clients and await their exit. The Rust workspace service is shared among clients and may finish a write after the client disconnects. Interrupted writes are not automatically retried; inspect status first. Only supply authorized context to the profile's selected model.

## Verify

From this directory, after installing dependencies:

```bash
npm test
```

Tests load the official Cordis, tool, command, and prompt services and invoke the actual Python runtime in temporary workspaces. They cover proposal validation, stale snapshots, feedback, dynamic harness loading, cancellation and plugin disposal. Model responses in these tests are explicit fixtures; no provider calls are made.
