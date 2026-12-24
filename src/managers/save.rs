use std::sync::Arc;
use std::time::Duration;

use crate::managers::modules::ModuleManager;

pub fn start_save_loop(modules: Arc<ModuleManager>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let interval = crate::config_snapshot().wrapped_save_interval.max(30) as u64;
        crate::systems::scheduler::set_interval("save_all", interval);
        let mut ticker = tokio::time::interval(Duration::from_secs(interval));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let modules = modules.clone();
            let result = crate::systems::scheduler::run("save_all", "schedule", async move {
                let modules = modules.clone();
                tokio::task::spawn_blocking(move || {
                    if let Some(state) = crate::state::try_state() {
                        state.save_all();
                    }
                    futures::executor::block_on(modules.save_all());
                })
                .await
                .map_err(|err| format!("Cykliczny zapis danych nie powiodl sie: {err}"))?;
                Ok(())
            })
            .await;
            if let Err(err) = result {
                tracing::error!("[Save] {err}");
            }
        }
    })
}
