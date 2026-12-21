use std::sync::Arc;
use std::time::Duration;

use crate::managers::modules::ModuleManager;

pub fn start_save_loop(modules: Arc<ModuleManager>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let interval = crate::config_snapshot().wrapped_save_interval.max(30) as u64;
        let mut ticker = tokio::time::interval(Duration::from_secs(interval));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let modules = modules.clone();
            let result = tokio::task::spawn_blocking(move || {
                if let Some(state) = crate::state::try_state() {
                    state.save_all();
                }
                futures::executor::block_on(modules.save_all());
            })
            .await;
            if let Err(err) = result {
                tracing::error!("[Save] Cykliczny zapis danych nie powiodl sie: {err}");
            }
        }
    })
}
