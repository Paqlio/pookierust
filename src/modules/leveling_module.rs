use crate::core::{BotModule, BoxFuture, ModuleRegistration};

/// Moduł poziomów. Obsługa XP za wiadomości oraz pętla XP za kanały głosowe
/// znajdują się w `crate::events::leveling` (pętla głosowa startuje po zdarzeniu Ready,
/// ponieważ wymaga dostępu do cache i HTTP z kontekstu Discorda).
pub struct LevelingModule;

impl BotModule for LevelingModule {
    fn name(&self) -> &'static str {
        "poziomy"
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async {
            tracing::info!("[Leveling] System poziomów gotowy (XP z czatu i voice).");
            Ok(())
        })
    }

    fn save<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {
            crate::state::state().levels.save();
            crate::state::state().weekly.save();
        })
    }
}

inventory::submit! {
    ModuleRegistration {
        create: || Box::new(LevelingModule) as Box<dyn BotModule>,
    }
}
