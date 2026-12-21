use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::logs::snapshot::MessageSnapshot;

struct CacheInner {
    max_entries: usize,
    sequence: u64,
    entries: HashMap<String, (MessageSnapshot, u64)>,
    order: VecDeque<(String, u64)>,
    hits: u64,
    misses: u64,
}

#[derive(Clone)]
pub struct MessageLogCache {
    inner: Arc<Mutex<CacheInner>>,
}

impl MessageLogCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(CacheInner {
                max_entries: max_entries.max(32),
                sequence: 0,
                entries: HashMap::new(),
                order: VecDeque::new(),
                hits: 0,
                misses: 0,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn put(&self, snapshot: MessageSnapshot) {
        let mut inner = self.lock();
        let id = snapshot.message_id.clone();
        inner.sequence = inner.sequence.wrapping_add(1);
        let sequence = inner.sequence;
        inner.entries.insert(id.clone(), (snapshot, sequence));
        inner.order.push_back((id, sequence));
        while inner.entries.len() > inner.max_entries {
            let Some((oldest, oldest_seq)) = inner.order.pop_front() else {
                break;
            };
            if inner
                .entries
                .get(&oldest)
                .is_some_and(|(_, current)| *current == oldest_seq)
            {
                inner.entries.remove(&oldest);
            }
        }
        if inner.order.len() > inner.max_entries * 2 {
            let order = std::mem::take(&mut inner.order);
            inner.order = order
                .into_iter()
                .filter(|(id, seq)| {
                    inner
                        .entries
                        .get(id)
                        .is_some_and(|(_, current)| current == seq)
                })
                .collect();
        }
    }

    pub fn get(&self, message_id: &str) -> Option<MessageSnapshot> {
        let mut inner = self.lock();
        match inner
            .entries
            .get(message_id)
            .map(|(value, _)| value.clone())
        {
            Some(value) => {
                inner.hits = inner.hits.saturating_add(1);
                Some(value)
            }
            None => {
                inner.misses = inner.misses.saturating_add(1);
                None
            }
        }
    }

    pub fn hits(&self) -> u64 {
        self.lock().hits
    }

    pub fn misses(&self) -> u64 {
        self.lock().misses
    }

    pub fn hit_rate(&self) -> f64 {
        let inner = self.lock();
        let total = inner.hits + inner.misses;
        if total == 0 {
            0.0
        } else {
            (inner.hits as f64 * 1000.0 / total as f64).round() / 10.0
        }
    }

    pub fn remove(&self, message_id: &str) {
        let mut inner = self.lock();
        inner.entries.remove(message_id);
    }

    pub fn size(&self) -> usize {
        self.lock().entries.len()
    }

    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.entries.clear();
        inner.order.clear();
    }
}
