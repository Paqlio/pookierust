use std::sync::OnceLock;
use std::time::Duration;

use crate::core::{BoxFuture, BotModule, ModuleRegistration};

fn started(key: &'static str) -> bool {
    static STARTED: OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> =
        OnceLock::new();
    let store = STARTED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
    !guard.insert(key)
}

fn spawn_loop(
    key: &'static str,
    task_id: &'static str,
    initial_delay: Duration,
    period: Duration,
    run: fn() -> BoxFuture<'static, ()>,
) {
    if started(key) {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(initial_delay).await;
        let mut ticker = tokio::time::interval(period);
        loop {
            ticker.tick().await;
            let _ = crate::systems::scheduler::run(task_id, "schedule", async move {
                run().await;
                Ok(())
            })
            .await;
        }
    });
}

fn workflow_tick_future() -> BoxFuture<'static, ()> {
    Box::pin(async {
        crate::events::workflows::schedule_tick().await;
    })
}

fn backup_tick_future() -> BoxFuture<'static, ()> {
    Box::pin(async {
        crate::systems::backups::auto_tick().await;
    })
}

struct WorkflowSchedulerModule;

impl BotModule for WorkflowSchedulerModule {
    fn name(&self) -> &'static str {
        "workflows scheduler"
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            spawn_loop(
                "workflows scheduler",
                "workflows_scheduler",
                Duration::from_secs(30),
                Duration::from_secs(30),
                workflow_tick_future,
            );
            Ok(())
        })
    }
}

struct ServerBackupSchedulerModule;

impl BotModule for ServerBackupSchedulerModule {
    fn name(&self) -> &'static str {
        "server backups scheduler"
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            crate::systems::backups::normalize_backups();
            let state = crate::state::state();
            state.automod.write(|automod| {
                crate::events::automod::normalize_automod_state(automod);
            });
            state.automod.save();
            spawn_loop(
                "server backups scheduler",
                "backups_scheduler",
                Duration::from_secs(300),
                Duration::from_secs(1800),
                backup_tick_future,
            );
            Ok(())
        })
    }
}

inventory::submit! {
    ModuleRegistration { create: || Box::new(WorkflowSchedulerModule) as Box<dyn BotModule> }
}

inventory::submit! {
    ModuleRegistration { create: || Box::new(ServerBackupSchedulerModule) as Box<dyn BotModule> }
}
