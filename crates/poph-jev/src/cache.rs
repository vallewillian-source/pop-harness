use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::types::{GuardId, GuardStage, JevResponse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DecisionKey {
    Legacy(u64),
    Guard(GuardId, GuardStage, u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheOptions {
    pub ttl: Duration,
    pub capacity: usize,
}

impl Default for CacheOptions {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(300),
            capacity: 4096,
        }
    }
}

#[derive(Debug)]
struct Entry {
    response: JevResponse,
    created: Instant,
}

#[derive(Debug)]
pub struct DecisionCache {
    options: CacheOptions,
    entries: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    map: HashMap<DecisionKey, Entry>,
    order: VecDeque<DecisionKey>,
}

impl DecisionCache {
    pub fn new(options: CacheOptions) -> Self {
        Self {
            options,
            entries: Mutex::new(State::default()),
        }
    }

    pub fn get(&self, key: u64) -> Option<JevResponse> {
        self.get_key(DecisionKey::Legacy(key))
    }

    pub(crate) fn get_key(&self, key: DecisionKey) -> Option<JevResponse> {
        let mut state = self.lock();
        let entry = state.map.get(&key)?;
        if entry.created.elapsed() > self.options.ttl {
            state.map.remove(&key);
            state.order.retain(|item| *item != key);
            return None;
        }
        Some(entry.response.clone())
    }

    pub fn insert(&self, key: u64, response: JevResponse) {
        self.insert_key(DecisionKey::Legacy(key), response);
    }

    pub(crate) fn insert_key(&self, key: DecisionKey, response: JevResponse) {
        let mut state = self.lock();
        self.remove_expired(&mut state);
        while state.map.len() >= self.options.capacity.max(1) {
            match state.order.pop_front() {
                Some(oldest) => {
                    state.map.remove(&oldest);
                }
                None => break,
            }
        }
        if state
            .map
            .insert(
                key,
                Entry {
                    response,
                    created: Instant::now(),
                },
            )
            .is_none()
        {
            state.order.push_back(key);
        }
    }

    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        state.map.clear();
        state.order.clear();
    }

    fn remove_expired(&self, state: &mut State) {
        let ttl = self.options.ttl;
        state.map.retain(|_, entry| entry.created.elapsed() <= ttl);
        let live_keys: Vec<DecisionKey> = state.map.keys().copied().collect();
        state.order.retain(|key| live_keys.contains(key));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        match self.entries.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        }
    }
}

pub fn key(gate: crate::types::IdGate, state_hash: u64) -> u64 {
    let base = state_hash.rotate_left(7) ^ ((gate as u64) << 59);
    base.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}
