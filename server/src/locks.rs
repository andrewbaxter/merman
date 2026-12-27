use {
    crate::events::Events,
    merman_api::{
        Event,
        EventLock,
        Lock,
    },
    std::{
        collections::HashMap,
        path::Path,
        sync::Mutex,
        time::{
            Duration,
            Instant,
        },
    },
};

const LOCK_TTL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Locks {
    held: Mutex<HashMap<String, (String, Instant)>>,
}

impl Locks {
    pub fn locks_acquire(&self, events: &Events, path: &str, client: &str) -> Result<(), String> {
        let mut held = self.held.lock().unwrap();
        let now = Instant::now();
        if let Some((holder, expires)) = held.get(path) {
            if holder != client && *expires > now {
                return Err(holder.clone());
            }
        }
        let fresh =
            held.insert(path.to_string(), (client.to_string(), now + LOCK_TTL)).is_none_or(|(h, _)| h != client);
        drop(held);
        if fresh {
            events.events_publish(Event::Lock(EventLock {
                path: path.to_string(),
                holder: client.to_string(),
                held: true,
            }));
        }
        return Ok(());
    }

    pub fn locks_any(&self) -> bool {
        return !self.locks_list().is_empty();
    }

    pub fn locks_expire(&self, events: &Events) {
        let now = Instant::now();
        let mut expired = vec![];
        self.held.lock().unwrap().retain(|path, (holder, expires)| {
            if *expires > now {
                return true;
            }
            expired.push((path.clone(), holder.clone()));
            return false;
        });
        for (path, holder) in expired {
            events.events_publish(Event::Lock(EventLock {
                path: path,
                holder: holder,
                held: false,
            }));
        }
        return;
    }

    pub fn locks_holder_within(&self, path: &Path, client: &str) -> Option<String> {
        let now = Instant::now();
        return self
            .held
            .lock()
            .unwrap()
            .iter()
            .find(
                |(held, (holder, expires))| holder != client && *expires > now &&
                    Path::new(held).starts_with(path),
            )
            .map(|(_, (holder, _))| holder.clone());
    }

    pub fn locks_list(&self) -> Vec<Lock> {
        let now = Instant::now();
        return self
            .held
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (_, expires))| *expires > now)
            .map(|(path, (holder, _))| Lock {
                path: path.clone(),
                holder: holder.clone(),
            })
            .collect();
    }

    pub fn locks_refresh(&self, client: &str) {
        let expires = Instant::now() + LOCK_TTL;
        for (holder, until) in self.held.lock().unwrap().values_mut() {
            if holder == client {
                *until = expires;
            }
        }
        return;
    }

    pub fn locks_release(&self, events: &Events, path: &str, client: &str) {
        let mut held = self.held.lock().unwrap();
        if !held.get(path).is_some_and(|(holder, _)| holder == client) {
            return;
        }
        held.remove(path);
        drop(held);
        events.events_publish(Event::Lock(EventLock {
            path: path.to_string(),
            holder: client.to_string(),
            held: false,
        }));
        return;
    }
}
