# Architecture contract

Status: accepted. This document defines constraints, not suggested conventions.
Read it before changing application structure. Changes to this contract require
an explicit architecture discussion and a separate reviewed change.

## Package targets and launch inputs

One Cargo workspace contains exactly two packages:

- `crates/lyfy`: package and library `lyfy`, owning system maintenance logic.
- `crates/lyfy-cli`: package `lyfy-cli`, owning the executable named `lyfy`.

The root Cargo.toml is a virtual workspace manifest. Members share Cargo.lock,
target, package metadata and common dependency versions. Each member declares
its own dependencies. Only lyfy-cli depends on lyfy; the library cannot depend
on the CLI. No third package is needed for configuration loading.

`crates/lyfy-cli/src/main.rs` is a small bootstrap: parse an input, resolve launch
settings, construct a context, invoke the library, display returned data and
choose the exit code. It contains no system maintenance logic.

`crates/lyfy-cli/src/inputs/` owns CLI arguments, environment variables, XDG discovery,
TOML reading, precedence and launch presentation preferences. `format` and
`config_file` belong here. The library never reads these sources. Its modules
cannot import input code: inputs are compiled only into the CLI package.

clap, TOML and presentation libraries are dependencies of lyfy-cli alone.
There is no cli feature on the library. `cargo build -p lyfy` builds the
library without launch dependencies; `cargo build -p lyfy-cli` builds the
executable and its library dependency. A future input adapts to the same
library API; it does not become a new layer inside the library.

The library owns typed Config and validates domain invariants. The CLI owns
launch defaults, discovery, file reading, TOML parsing and flag/ENV/config
precedence, and passes resolved Config to Context. Library callers construct
Config directly. System artifacts such as pacman.conf and stored snapshots
are separate: their parsing belongs to the corresponding core infrastructure
adapter, because it observes or persists managed system state.

There is no output layer, transport layer, server, RPC protocol or event bus.
Results remain ordinary return values. An optional synchronous, per-call
observer exposes inspection timing/findings/coverage and capture progress.
Explicit capture-only save requests can emit private archive byte chunks to
their launch input; ordinary save reports contain no file payloads.
It cannot dispatch commands. Rendering feedback in the executable does not
create an application subsystem; the library never renders or elevates.

## Exactly four commands

The public `lyfy::Request` enum and the CLI each contain exactly:

1. `lint`: inspect the current system against the Arch policy.
2. `fmt`: plan or execute supported deterministic policy fixes.
3. `save`: capture concrete system state for the selected host.
4. `apply`: plan or execute reconciliation with a saved host snapshot.

A command is an operation, not a boolean setting, configuration key, flag,
plugin name or dynamically registered handler. The `--write` flag grants
execution permission to an existing fmt/apply request. It cannot be enabled
by configuration or environment variables. Lint's sudo policy is owned by
inputs: `--elevate=auto` is the default, requesting authentication when stdin
and stderr are terminals and the target root is `/`. Bare `--elevate` requires
sudo regardless of those conditions; `--elevate=never` disables the request.
The child runs only read-only lint with the caller's resolved settings and
`--elevate=never`. The policy has no configuration key or ENV override; the
library never decides to elevate or invokes authentication itself.
Save uses the same input-owned elevation modes for protected capture. Its
capture_only request writes only disposable private storage and an archive
observer channel. The caller validates that channel and publishes normally.
Adding a fifth command requires
a discussion; helper code must not become an extra command implicitly.

Apply uses the same input-owned elevation modes. The caller prepares pinned,
verified archives with its own storage access. A one-shot executor imports them
into disposable sources, replans and preflights metadata, then executes only the
explicit apply request. Trusted system journals/receipts are root-owned; caller
history can supply home receipts but cannot authorize system replacements.
The caller publishes confirmed receipts with a concurrent-history check.
Private input messages are invocation details, not a library transport subsystem.

## Library layers

```mermaid
flowchart TD
    I[Launch inputs] --> A[Core API and dispatcher]
    A --> L[lint operation]
    A --> F[fmt operation]
    A --> S[save operation]
    A --> P[apply operation]
    L --> V[Shared services]
    F --> V
    S --> V
    P --> V
    V --> R[Infrastructure adapters]
    V --> D[Domain types and rules]
    R --> D
```

The library contains exactly four layer directories. They have these responsibilities:

| Layer | Owns | May depend on |
| --- | --- | --- |
| `domain` | Validated settings, state types, rule definitions, plans, results, pure comparison rules | Domain and pure libraries |
| `application` | The sequence and execution policy of each command | Domain and services |
| `services` | Reusable application capabilities | Domain, infrastructure, acyclic service dependencies |
| `infrastructure` | Filesystem descriptors, persistence, process execution, pacman integration | Domain and infrastructure |

`lib.rs` is the public facade: private module declarations and explicit type
and function re-exports. Internal domain paths are not a public namespace.
`api.rs` owns Context, Request, Data, Outcome and the two operation entry points,
execute and execute_observed. It is the only composition root and the only
module allowed to dispatch to the application operations as a group.

Each operation exposes one `pub(crate) fn run` with its concrete result type.
These are implementation functions, not public library entry points. Ordinary
functions and an exhaustive Request match define the closed operation set;
there is no command registry, handler trait or class per operation.

Public report, plan, policy and result types are explicitly re-exported from
the crate root. File-inventory implementation types and persistence internals
remain private. This is a Rust source API, not a stable binary ABI. Public
module paths must not expose the internal layer layout. The CLI and external
consumers use the same root API.

## Application boundaries

There are exactly four flat application operation modules: `lint.rs`, `fmt.rs`, `save.rs`,
`apply.rs`. Their `mod.rs` only declares modules.

- Application operations never import or call other operations, including indirectly through
  a callback, dispatcher, service or alias. An operation must not invoke `execute`.
- Application operations do not read files, spawn processes, parse inputs, inspect ENV or
  render terminal text. They coordinate named capabilities.
- A service never calls an operation or the dispatcher. Infrastructure never
  calls a service or operation. Domain code has no OS access.
- Public functions take explicit inputs and return typed values or errors.
  No global mutable context, ambient launch-setting dependencies or hidden
  execution permission.

For example, fmt and apply share the `transactions` service. fmt does not call
the apply operation. Likewise lint and fmt share `inspection`; fmt does not run
the lint command.

## Shared capabilities

| Service | Responsibility |
| --- | --- |
| `inspection` | Run the Arch catalog and return findings and skipped checks |
| `remediation` | Convert automatically fixable findings to file changes |
| `files` | Observe a concrete target node with bounded content reads |
| `capture` | Walk managed scopes, verify observations and store content objects |
| `snapshots` | Resolve pinned bases, read prior history and commit host snapshots through the configured store |
| `reconciliation` | Build a three-way file plan and a package comparison |
| `transactions` | Preflight, back up preimages, write files, journal and record receipts |
| `packages` | Expose inventory capture and supported package restoration |
| `session` | Hold repository and state locks for mutating operations |

Services are capabilities, not a collection of functions called `utils`,
`helpers`, `common`, `base` or `manager`. New shared logic goes into the
capability that owns the invariant. Add a new narrowly named capability only
when its responsibility cannot be expressed by an existing one.

