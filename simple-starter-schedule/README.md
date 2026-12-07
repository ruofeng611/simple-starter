# simple-starter-schedule

English | [简体中文](README.zh-CN.md)

> **Experimental status and unsafe boundaries**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.
> - Trait injection reconstructs `Arc<dyn Trait>` by recording the vtable and the data pointer at the moment of trait object coercion, which relies on the current fat-pointer layout of Rust. That layout is neither a language-standard guarantee nor a stable ABI — run the tests before upgrading the compiler.
> - A reconstructed vtable is valid only inside the current process; it must never be persisted or passed across processes.

`simple-starter-schedule` is the **scheduled job plugin** of the simple-starter framework: jobs are declared with macros, assembled by the plugin during startup, and run and shut down under framework management.

- A job is a *registration entry + job body* pair: the macro registers the job description at compile time, and the plugin resolves the target instance in the finalize phase and builds the job body;
- jobs are started and shut down by the framework's background task machinery, so a job body can safely hold component instances;
- the trigger can be written on the macro as a default, or overridden by configuration and disabled per environment;
- the plugin must be registered explicitly, otherwise no job is ever scheduled.

## I. Quick start

```rust
use std::sync::Arc;
use simple_starter_core::{Application, component, tracing};
use simple_starter_schedule::{SchedulePlugin, cron_job, scheduled};

// Component method job: the job body is a component method whose dependencies are injected into the component during assembly
#[component]
pub struct HeartbeatService {
    #[inject]
    repository: Arc<Repository>, // any registered component
}

#[scheduled]
impl HeartbeatService {
    #[cron_job(every = "30s")]
    async fn tick(&self) {
        tracing::info!("心跳: {}", self.repository.name());
    }
}

// Free function job: a parameterless async fn
#[cron_job("0 0 3 * * *")]
async fn daily_cleanup() {
    tracing::info!("每日清理");
}

fn main() {
    Application::new()
        .register_plugin(SchedulePlugin::new())
        .run();
}
```

## II. Job forms

| Form | Declaration | Signature requirements | Dependency source |
|---|---|---|---|
| Component method | annotate the component `impl` block with `#[scheduled]` and add `#[cron_job(...)]` to methods inside it | `async`, takes only `&self`, returns `()` | component field injection (performed during assembly) |
| Free function | annotate the function itself with `#[cron_job(...)]` | parameterless `async fn` | none; when configuration or components are needed, enable `[app] enable_global_snapshot` and read them through `app_config()` / `app_container()` |

**How to choose**: use the component method form when the job body needs injected dependencies (business services, repositories, configuration components); the free function form is enough for purely utilitarian actions (cleaning temporary files, emitting metrics).

A non-conforming signature is reported at compile time: `#[cron_job]` method must be `async` / must take `&self` / must return `()`. When a method carries `#[cron_job]` but the enclosing `impl` block lacks `#[scheduled]`, the error reads `requires #[scheduled] on the enclosing impl block`.

## III. Job names and configuration keys

The job name serves both as the **configuration key** and as the log identifier:

| Form | Default job name | Example |
|---|---|---|
| Component method | `short type name::method name` | `HeartbeatService::tick` |
| Free function | function name (without the module path) | `daily_cleanup` |

- Default names can collide (same-named free functions in two modules, or `a::Service::tick` and `b::Service::tick`); duplicates are reported at startup — disambiguate with an explicit name:

  ```rust
  #[cron_job(every = "30s", name = "heartbeat")]
  ```

- A single component type may carry several `#[scheduled] impl` blocks, and every marked method in each block is registered.

## IV. Triggers

Macro parameters provide the **default**, which may be left empty and delegated to configuration:

| Syntax | Meaning |
|---|---|
| `#[cron_job("*/5 * * * * *")]` | cron expression: six second-level fields (second minute hour day month weekday) |
| `#[cron_job(every = "30s")]` | fixed interval: integer + `s` / `m` / `h` / `d` |
| `#[cron_job]` | the whole trigger comes from configuration |

- cron expressions are interpreted in the time zone given by `[app] timezone` (default `local`);
- `expr` and `every` are mutually exclusive: supplying both on the macro is a compile error, and when neither is supplied the configuration must provide one, otherwise startup fails;
- **the first run is not at startup**: a job with `every = "30s"` first executes about 30 seconds after startup, and cron jobs align to the next matching instant.

## V. Configuration

Job overrides and disables live in the `[cron]` section; the time zone lives in `[app]` and is shared with log timestamps:

| Key | Type | Default | Description |
|---|---|---|---|
| `[app] timezone` | string | `local` | shared by trigger computation and log timestamps: `local` (host time zone) or `+HH:MM` / `-HH:MM` |
| `[cron] shutdown_grace_ms` | integer | `5000` | grace period in milliseconds to wait for in-flight jobs on shutdown; jobs still running after it expires are forcibly aborted |
| `[cron.jobs."<job name>"]` · `expr` | string | — | overrides the cron expression on the macro |
| `[cron.jobs."<job name>"]` · `every` | string | — | overrides the fixed interval on the macro |
| `[cron.jobs."<job name>"]` · `enabled` | boolean | `true` | set to `false` to disable the job |

```toml
[app]
timezone = "+08:00"

[cron]
shutdown_grace_ms = 5000

# Override the trigger from the macro (a full replacement, handy for tuning the frequency per environment)
[cron.jobs."HeartbeatService::tick"]
every = "10s"

# Disable the job
[cron.jobs.daily_cleanup]
enabled = false
```

- **Overrides are full replacements**: as soon as the configuration provides either `expr` or `every`, the configured trigger is used as-is and is never mixed with the macro default; when only `enabled` is set, the macro default stays in effect.
- Effective precedence (guaranteed by the configuration merge order in core): macro default < plugin default configuration < user `add_default_config` < `application.toml` < profile configuration (e.g. `application-dev.toml`), so profile layering works naturally.
- **Startup validation** (so configuration never fails silently): an unregistered job name, an invalid expression, or a job declaring both `expr` and `every` makes the application fail at startup and points to the specific job; the error message also lists the registered job names. Jobs with `enabled = false` are not built and their expressions are not validated.

## VI. Runtime semantics

| Concern | Behavior |
|---|---|
| Trigger advance | advances from the previous target instant, so long periods do not accumulate drift; when a run takes longer than the job period, the schedule jumps past the current instant — **no overlap and no catch-up** |
| Concurrency | a job runs serially: the next wait begins only after the current job body finishes |
| Fault isolation | every trigger runs in its own task; a single panic only logs an error (including the panic payload), and subsequent periods continue as usual |
| Shutdown | stop further triggers → grant the grace period to in-flight job bodies → abort them forcibly on timeout; components are destroyed only after shutdown completes, so component instances held by job bodies never block destruction |

Logging on the scheduling side:

| Log | Level | Meaning |
|---|---|---|
| `Scheduled job registered: [name]` | INFO | the job has been built (at startup) |
| `Scheduled job [name] disabled by configuration` | INFO | disabled by configuration, not built |
| `No scheduled jobs registered.` | INFO | no job was registered at all |
| `Scheduled job [name] triggered` | DEBUG | one trigger round has started |
| `Scheduled job [name] panicked: …` | ERROR | the job body panicked (already isolated) |
| `Scheduled job [name] stopped: …` | ERROR | the trigger can no longer be computed (e.g. the expression never matches); the job stops |
| `Scheduled job [name] exceeded the shutdown grace period; aborting` | WARN | an in-flight job exceeded the grace period on shutdown and was forcibly aborted |
| `All scheduled jobs stopped.` | INFO | all job drivers have exited (shutdown flow) |

The scheduling side never prints absolute trigger instants or countdowns — the timestamp of a log line is the event time; business logs inside job bodies are emitted by the job bodies themselves.

## VII. Constraints and troubleshooting

- **The plugin must be registered**: without `SchedulePlugin`, jobs are never scheduled and the startup log contains no job listing.
- **Component method jobs require the target type to be registered as a component** (`#[component]` / `#[provider]`), otherwise startup fails.
- **Avoid synchronous blocking on worker threads**: blocking calls inside a job body (`std::thread::sleep`, synchronous IO, long CPU-bound work) occupy a runtime worker thread and slow down other jobs and timers on that thread; this is especially noticeable with `[runtime] worker_thread_num = 1`.
- Common errors:

| Error | Cause |
|---|---|
| `Duplicate scheduled job name: '…'` | duplicate job name; disambiguate with `name = "..."` |
| `Unknown scheduled job(s) in [cron.jobs]: […]` | the configuration names a job that does not exist (usually a typo); the error lists the registered jobs |
| `invalid cron expression '…'` / `invalid interval '…'` | invalid trigger |
| `declares both expr and every` / `declares neither expr nor every` | the trigger was given twice or not at all (a conflict on the macro surfaces as a compile error) |
