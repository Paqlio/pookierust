use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use futures::FutureExt;
use serenity::all::{Context, FullEvent};

use crate::core::{EventHandler, EventKind, event_kind};

pub struct EventManager {
    handlers: Vec<Box<dyn EventHandler>>,
    by_kind: HashMap<EventKind, Vec<usize>>,
}

impl EventManager {
    pub fn new() -> Self {
        let handlers: Vec<Box<dyn EventHandler>> =
            inventory::iter::<crate::core::EventRegistration>
                .into_iter()
                .map(|registration| (registration.create)())
                .collect();
        let mut by_kind: HashMap<EventKind, Vec<usize>> = HashMap::new();
        for (index, handler) in handlers.iter().enumerate() {
            for kind in handler.events() {
                by_kind.entry(*kind).or_default().push(index);
            }
        }
        Self { handlers, by_kind }
    }

    pub async fn dispatch(&self, ctx: &Context, event: &FullEvent) {
        let kind = event_kind(event);
        let Some(indices) = self.by_kind.get(&kind) else {
            return;
        };
        for &index in indices {
            if let Some(handler) = self.handlers.get(index)
                && AssertUnwindSafe(handler.handle(ctx, event))
                    .catch_unwind()
                    .await
                    .is_err()
            {
                crate::metrics::metrics()
                    .event_errors
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::error!("[Events] Handler panikowal dla zdarzenia {kind:?}.");
            }
        }
    }

    pub fn count(&self) -> usize {
        self.handlers.len()
    }

    pub fn route_count(&self, kind: EventKind) -> usize {
        self.by_kind.get(&kind).map(Vec::len).unwrap_or(0)
    }
}

impl Default for EventManager {
    fn default() -> Self {
        Self::new()
    }
}

pub type SharedEventManager = Arc<EventManager>;
