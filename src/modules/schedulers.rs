use std::time::Duration;

use crate::core::{BotModule, BoxFuture, ModuleRegistration};

type TickFn = fn() -> BoxFuture<'static, Result<(), String>>;

struct SimpleModule {
    name: &'static str,
    dependencies: &'static [&'static str],
    tick: Option<TickFn>,
}

impl BotModule for SimpleModule {
    fn name(&self) -> &'static str {
        self.name
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let Some(tick) = self.tick {
                spawn_scheduler(self.name, tick, 30);
            }
            Ok(())
        })
    }
}

fn task_id_for(name: &str) -> &'static str {
    match name {
        "ranking tygodniowy" => "weekly_ranking",
        "pytanie dnia" => "daily_question",
        "kolekcja" => "collection_expiry",
        _ => "unknown_task",
    }
}

fn spawn_scheduler(name: &'static str, tick: TickFn, seconds: u64) {
    static STARTED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    let started = STARTED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    if let Ok(mut guard) = started.lock()
        && !guard.insert(name.to_string()) {
            return;
        }
    let task_id = task_id_for(name);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(seconds));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let _ = crate::systems::scheduler::run(task_id, "schedule", tick()).await;
        }
    });
}

pub(crate) async fn daily_question_tick() -> Result<(), String> {
    let state = crate::state::state();
    let settings = crate::config_snapshot();
    let now = chrono::Local::now();
    use chrono::Timelike;
    if now.hour() != settings.question_hour.max(0) as u32 || now.minute() != settings.question_minute.max(0) as u32 {
        return Ok(());
    }
    let today = now.format("%Y-%m-%d").to_string();
    let should = state.questions.read(|data| data.settings.enabled && data.settings.last_published_date != today);
    if !should {
        return Ok(());
    }
    if let Some(ctx) = crate::runtime::context() {
        crate::commands::daily_question::publish_random(ctx, true)
            .await
            .map(|_| ())
            .map_err(|err| format!("Nie udało się opublikować pytania dnia: {err}"))?;
    }
    Ok(())
}

fn daily_question_task() -> BoxFuture<'static, Result<(), String>> {
    Box::pin(daily_question_tick())
}

pub(crate) fn weekly_tick() {
    let state = crate::state::state();
    use chrono::Datelike;
    let now = chrono::Local::now();
    let current_week = state.weekly.week_start_date();
    let today = now.date_naive();
    if now.weekday().num_days_from_monday() == 0 && today != current_week && state.weekly.sorted().is_empty() {
        state.weekly.reset_week();
    }
}

fn weekly_task() -> BoxFuture<'static, Result<(), String>> {
    Box::pin(async {
        weekly_tick();
        Ok(())
    })
}

fn collection_expiry_task() -> BoxFuture<'static, Result<(), String>> {
    Box::pin(async {
        let now = crate::storage::collection::now_epoch();
        tokio::task::spawn_blocking(move || {
            crate::storage::collection::expire_stale_rolls(None, now);
        })
        .await
        .map_err(|err| format!("Wygaszanie losowań nie powiodło się: {err}"))
    })
}

type ModuleDef = (&'static str, &'static [&'static str], Option<TickFn>);

const ALL_MODULES: &[ModuleDef] = &[
    ("sugestie", &[], None),
    ("giveawaye", &[], None),
    ("ankiety", &[], None),
    ("ogloszenia", &[], None),
    ("kanaly tymczasowe", &[], None),
    ("ranking tygodniowy", &[], Some(weekly_task)),
    ("quiz anime", &[], None),
    ("role", &[], None),
    ("moderacja", &[], None),
    ("zaproszenia", &[], None),
    ("moneta", &[], None),
    ("pytanie dnia", &[], Some(daily_question_task)),
    ("harmonogram anime", &[], None),
    ("message logs", &[], None),
    ("workflows", &[], None),
    ("custom commands", &[], None),
    ("server backups", &[], None),
    ("automod", &[], None),
    ("poziomy", &[], None),
    ("analityka", &[], None),
    ("kolekcja", &[], Some(collection_expiry_task)),
];

macro_rules! module_registration {
    ($fn_name:ident, $index:expr) => {
        #[allow(dead_code)]
        fn $fn_name() -> Box<dyn BotModule> {
            let (name, dependencies, tick) = ALL_MODULES[$index];
            Box::new(SimpleModule {
                name,
                dependencies,
                tick,
            })
        }
    };
}

module_registration!(m0, 0);
module_registration!(m1, 1);
module_registration!(m2, 2);
module_registration!(m3, 3);
module_registration!(m4, 4);
module_registration!(m5, 5);
module_registration!(m6, 6);
module_registration!(m7, 7);
module_registration!(m8, 8);
module_registration!(m9, 9);
module_registration!(m10, 10);
module_registration!(m11, 11);
module_registration!(m12, 12);
module_registration!(m13, 13);
module_registration!(m14, 14);
module_registration!(m15, 15);
module_registration!(m16, 16);
module_registration!(m17, 17);
module_registration!(m18, 18);
module_registration!(m19, 19);
module_registration!(m20, 20);

inventory::submit! { ModuleRegistration { create: m0 } }
inventory::submit! { ModuleRegistration { create: m1 } }
inventory::submit! { ModuleRegistration { create: m2 } }
inventory::submit! { ModuleRegistration { create: m3 } }
inventory::submit! { ModuleRegistration { create: m4 } }
inventory::submit! { ModuleRegistration { create: m5 } }
inventory::submit! { ModuleRegistration { create: m6 } }
inventory::submit! { ModuleRegistration { create: m7 } }
inventory::submit! { ModuleRegistration { create: m8 } }
inventory::submit! { ModuleRegistration { create: m9 } }
inventory::submit! { ModuleRegistration { create: m10 } }
inventory::submit! { ModuleRegistration { create: m11 } }
inventory::submit! { ModuleRegistration { create: m12 } }
inventory::submit! { ModuleRegistration { create: m13 } }
inventory::submit! { ModuleRegistration { create: m14 } }
inventory::submit! { ModuleRegistration { create: m15 } }
inventory::submit! { ModuleRegistration { create: m16 } }
inventory::submit! { ModuleRegistration { create: m17 } }
inventory::submit! { ModuleRegistration { create: m19 } }
inventory::submit! { ModuleRegistration { create: m20 } }
